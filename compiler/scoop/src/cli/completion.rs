use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use clap::{CommandFactory, ValueEnum};
use scoop_toolchain::completion::{Candidate, Request};

use super::{args, external, package_manager};

#[derive(Clone, Copy, ValueEnum)]
pub(super) enum Shell {
    Bash,
    Zsh,
    Fish,
    Powershell,
}

pub(super) fn register(shell: Shell) -> io::Result<()> {
    let source = match shell {
        Shell::Bash => include_str!("completion/scoop.bash"),
        Shell::Zsh => include_str!("completion/scoop.zsh"),
        Shell::Fish => include_str!("completion/scoop.fish"),
        Shell::Powershell => include_str!("completion/scoop.ps1"),
    };
    io::stdout()
        .lock()
        .write_all(source.replace("@DRIVER@", args::DRIVER_NAME).as_bytes())
}

pub(super) fn query(request: &Request) -> Vec<Candidate> {
    let cli = args::Cli::command();
    // Do not mistake a global option's value for a command, even if it is named "pm".
    let mut index = 0;
    while let Some(word) = request
        .before
        .get(index)
        .filter(|word| word.starts_with('-'))
    {
        let Some(width) = args::option_width(&cli, OsStr::new(word)) else {
            return Vec::new();
        };
        index += width;
    }
    if index > request.before.len() {
        return request.complete(cli, &request.before);
    }
    let (globals, words) = request.before.split_at(index);
    let Ok(options) = cli
        .clone()
        .no_binary_name(true)
        .subcommand_required(false)
        .arg_required_else_help(false)
        .try_get_matches_from(globals)
    else {
        return Vec::new();
    };
    let cli = cli.mut_args(|arg| {
        if options.value_source(arg.get_id().as_str())
            == Some(clap::parser::ValueSource::CommandLine)
        {
            arg.hide(true)
        } else {
            arg
        }
    });
    let sysroot = options.get_one::<PathBuf>("sysroot").cloned();
    let Some((name, tail)) = words.split_first() else {
        let mut items = request.complete(cli, &[]);
        if !request.prefix.starts_with('-') {
            items.extend(installed(sysroot));
        }
        return items;
    };
    let child = if name == "pm" {
        package_manager::command(options.get_one::<PathBuf>("package_manager").cloned())
    } else if cli.find_subcommand(name).is_some() || name == "help" {
        if name == "run" {
            let mut argv = vec![OsString::from(args::DRIVER_NAME)];
            argv.extend(words.iter().map(OsString::from));
            if args::with_single_file_arguments(argv).len() != words.len() + 1 {
                return Vec::new();
            }
        }
        let pm = options.get_one::<PathBuf>("package_manager").cloned();
        return request.complete_with_workspace(cli, words, move |_, selection| {
            package_manager::command(pm.clone())
                .map(|pm| selection.query_pm(pm))
                .unwrap_or_default()
        });
    } else {
        external::command(OsStr::new(name), sysroot)
    };
    match child {
        Ok(command) => request.forward(command, tail),
        Err(_) => Vec::new(),
    }
}

// Enumerate names only. A Tab at the root must not launch installed programs.
fn installed(sysroot: Option<PathBuf>) -> impl Iterator<Item = Candidate> {
    let mut names = BTreeSet::new();
    for directory in external::directories(sysroot) {
        let Ok(entries) = std::fs::read_dir(directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let filename = entry.file_name();
            let Some(name) = filename
                .to_str()
                .and_then(|s| s.strip_prefix("scoop-"))
                .and_then(|s| s.strip_suffix(std::env::consts::EXE_SUFFIX))
            else {
                continue;
            };
            if scoop_toolchain::valid_tool_name(name) && executable(&entry.path()) {
                names.insert(name.to_owned());
            }
        }
    }
    names.into_iter().map(|value| Candidate {
        value,
        help: "External command".into(),
    })
}

fn executable(path: &Path) -> bool {
    let Ok(metadata) = path.metadata() else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 == 0 {
            return false;
        }
    }
    metadata.is_file()
}
