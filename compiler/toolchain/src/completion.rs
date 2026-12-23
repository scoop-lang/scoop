//! Shell-neutral dynamic completion shared by the installed tools and the PGO command.
//! See docs/specs/SCOOP-IMPL-SPEC.md for the external command protocol.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::process::{Command, Stdio};

use clap::{CommandFactory, ValueHint};
use clap_complete::engine::{self, ArgValueCandidates, CompletionCandidate};
use scoop_process::CommandExt;

mod workspace;
pub use workspace::Selection;

const QUERY: &str = "--_complete";
const VERSION: &str = "v1";

/// Decoded arguments before the cursor word and the two parts of that word.
#[derive(Debug, Default)]
pub struct Request {
    pub before: Vec<String>,
    pub prefix: String,
    pub suffix: String,
}

/// The value always includes any attached option name and matching suffix.
#[derive(Debug)]
pub struct Candidate {
    pub value: String,
    pub help: String,
}

/// Handle a query before starting the tool, including its argument validation.
pub fn serve<C: CommandFactory>() {
    serve_with(|request| request.complete(C::command(), &request.before));
}

/// The driver first decides whether the request belongs to another executable.
pub fn serve_with(complete: impl FnOnce(&Request) -> Vec<Candidate>) {
    let mut args = std::env::args_os().skip(1);
    if !args.next().is_some_and(|arg| arg == QUERY) {
        return;
    }
    let Some(request) = Request::parse(args) else {
        std::process::exit(2);
    };
    let result = complete(&request);
    let written = request.write(&result, io::stdout().lock());
    std::process::exit(i32::from(written.is_err()));
}

impl Request {
    fn parse(mut args: impl Iterator<Item = OsString>) -> Option<Self> {
        if args.next()? != VERSION {
            return None;
        }
        let field = |arg: OsString, tag| Some(arg.to_str()?.strip_prefix(tag)?.to_owned());
        Some(Self {
            prefix: field(args.next()?, 'p')?,
            suffix: field(args.next()?, 's')?,
            before: args.map(|arg| field(arg, 'w')).collect::<Option<_>>()?,
        })
    }

    fn matches(&self, value: &str) -> bool {
        !value.is_empty()
            && !value.chars().any(char::is_control)
            && value
                .strip_prefix(&self.prefix)
                .is_some_and(|tail| tail.ends_with(&self.suffix))
    }

    fn write(&self, candidates: &[Candidate], mut out: impl Write) -> io::Result<()> {
        writeln!(out, "{VERSION}")?;
        let mut seen = HashSet::new();
        for candidate in candidates {
            let value = &candidate.value;
            if self.matches(value) && seen.insert(value) {
                let help = candidate.help.replace(char::is_control, " ");
                writeln!(out, "{value}\t{help}")?;
            }
        }
        out.flush()
    }

    /// Query the same clap layout used to parse normal invocations.
    pub fn complete(&self, command: clap::Command, before: &[String]) -> Vec<Candidate> {
        self.complete_with(command, before, |command, _| command)
    }

    fn complete_with(
        &self,
        command: clap::Command,
        before: &[String],
        add_hints: impl FnOnce(clap::Command, &clap::ArgMatches) -> clap::Command,
    ) -> Vec<Candidate> {
        if before.iter().any(|arg| arg == "--") {
            return Vec::new();
        }
        let mut words = vec![OsString::from(command.get_name())];
        words.extend(before.iter().map(OsString::from));
        // Parse the committed words once, permitting an incomplete final option.
        let mut parser = command.clone().ignore_errors(true);
        let Ok(matches) = parser.try_get_matches_from_mut(&words) else {
            return Vec::new();
        };
        let mut command = with_hints(add_hints(command, &matches));
        let blocked = if self.prefix.is_empty() || self.prefix.starts_with('-') {
            unavailable_options(&parser, &matches)
        } else {
            HashSet::new()
        };
        // Attached values carry the option name in the candidate. Do not
        // run a value provider for an option that is already unavailable.
        if let Some((name, _)) = self.prefix.split_once('=')
            && blocked.contains(OsStr::new(name))
        {
            return Vec::new();
        }
        let index = words.len();
        words.push(self.prefix.clone().into());
        let cwd = std::env::current_dir().ok();
        engine::complete(&mut command, words, index, cwd.as_deref())
            .unwrap_or_default()
            .into_iter()
            .filter(|item| !item.is_hide_set() && !blocked.contains(item.get_value()))
            .filter_map(|item| {
                Some(Candidate {
                    value: item.get_value().to_str()?.to_owned(),
                    help: item.get_help().map(ToString::to_string).unwrap_or_default(),
                })
            })
            .collect()
    }

    /// A child receives only its own arguments. Never fall back to ordinary execution.
    pub fn forward(&self, mut command: Command, tail: &[String]) -> Vec<Candidate> {
        let output = command
            .args([QUERY, VERSION])
            .arg(format!("p{}", self.prefix))
            .arg(format!("s{}", self.suffix))
            .args(tail.iter().map(|arg| format!("w{arg}")))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .scoop_spawn()
            .and_then(|child| child.wait_with_output());
        let Ok(output) = output else {
            return Vec::new();
        };
        if !output.status.success() {
            return Vec::new();
        }
        parse_response(&output.stdout).unwrap_or_default()
    }
}

fn parse_response(bytes: &[u8]) -> Option<Vec<Candidate>> {
    let mut lines = std::str::from_utf8(bytes).ok()?.lines();
    if lines.next()? != VERSION {
        return None;
    }
    lines
        .map(|line| {
            let (value, help) = line.split_once('\t').unwrap_or((line, ""));
            if value.is_empty()
                || value.chars().any(char::is_control)
                || help.chars().any(char::is_control)
            {
                return None;
            }
            Some(Candidate {
                value: value.to_owned(),
                help: help.to_owned(),
            })
        })
        .collect()
}

// Read occurrences from clap, so a value that looks like an option isn't
// counted. Ignore missing required arguments while the line is being typed.
fn unavailable_options(
    mut scope: &clap::Command,
    mut selected: &clap::ArgMatches,
) -> HashSet<OsString> {
    let mut blocked = HashSet::new();
    while let Some((name, child)) = selected.subcommand() {
        let Some(subcommand) = scope.find_subcommand(name) else {
            return blocked;
        };
        scope = subcommand;
        selected = child;
    }
    let used = |arg: &clap::Arg| {
        selected.value_source(arg.get_id().as_str()) == Some(clap::parser::ValueSource::CommandLine)
    };
    let mut hide = |arg: &clap::Arg| {
        if let Some(name) = arg.get_long() {
            blocked.insert(format!("--{name}").into());
        }
        if let Some(name) = arg.get_short() {
            blocked.insert(format!("-{name}").into());
        }
    };
    for group in scope.get_groups() {
        if !group.clone().is_multiple() && selected.contains_id(group.get_id().as_str()) {
            for arg in scope
                .get_arguments()
                .filter(|arg| group.get_args().any(|id| id == arg.get_id()))
            {
                if !used(arg) {
                    hide(arg);
                }
            }
        }
    }
    for arg in scope.get_arguments() {
        let present = used(arg);
        if present
            && !matches!(
                arg.get_action(),
                clap::ArgAction::Append | clap::ArgAction::Count
            )
        {
            hide(arg);
        }
        for other in scope.get_arg_conflicts_with(arg) {
            if present {
                hide(other);
            }
            if used(other) {
                hide(arg);
            }
        }
    }
    blocked
}

// Keep completion-only hints off the validation and help paths.
fn with_hints(command: clap::Command) -> clap::Command {
    command
        .mut_subcommands(with_hints)
        .mut_args(|arg| match arg.get_long() {
            _ if arg.is_hide_set() => arg.add(ArgValueCandidates::new(Vec::new)),
            Some("target" | "build-target") => arg.add(ArgValueCandidates::new(|| {
                scoop_target_data::compilation_targets()
                    .map(|target| CompletionCandidate::new(target.canonical_triple()))
                    .collect::<Vec<_>>()
            })),
            Some(
                "sysroot" | "native-sysroot" | "target-dir" | "cache-dir" | "package-cache"
                | "dump-dir",
            ) => arg.value_hint(ValueHint::DirPath),
            _ => arg,
        })
}
