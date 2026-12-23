//! Local workspace hints for the driver and package manager.

use std::path::PathBuf;

use clap::{ArgMatches, Command};
use clap_complete::engine::{ArgValueCandidates, CompletionCandidate};
use scoop_manifest::{DependencyCoordinateKey, package::SubprojectRole};

/// Context for a member name (no role) or a project registered by selected members.
pub struct Selection {
    pub input: Option<PathBuf>,
    pub workspace: bool,
    pub packages: Vec<DependencyCoordinateKey>,
    pub role: Option<SubprojectRole>,
}

impl Selection {
    /// Ask the paired PM for the same suggestions as `members`. Forward only
    /// selectors, since driver-specific options are not PM arguments.
    pub fn query_pm(self, pm: std::process::Command) -> Vec<String> {
        let mut words = vec!["members".to_owned()];
        if let Some(input) = self.input {
            words.push(input.into_os_string().into_string().expect("UTF-8 request"));
        }
        if self.workspace {
            words.push("--workspace".to_owned());
        }
        for package in self.packages {
            words.extend(["-p".to_owned(), package.to_string()]);
        }
        words.push(
            match self.role {
                None => "--package",
                Some(SubprojectRole::Example) => "--example",
                Some(SubprojectRole::TestCone) => "--test-cone",
            }
            .to_owned(),
        );
        super::Request::default()
            .forward(pm, &words)
            .into_iter()
            .map(|item| item.value)
            .collect()
    }

    fn from_matches(args: &ArgMatches, role: Option<SubprojectRole>) -> Self {
        let input = ["root_input", "inputs", "input", "path"]
            .into_iter()
            .find_map(|id| args.try_get_many::<PathBuf>(id).ok()??.next().cloned());
        let packages = ["package", "member", "members"]
            .into_iter()
            .find_map(|id| {
                Some(
                    args.try_get_many::<DependencyCoordinateKey>(id)
                        .ok()??
                        .cloned()
                        .collect(),
                )
            })
            .unwrap_or_default();
        Self {
            input,
            workspace: args.try_get_one::<bool>("workspace").ok().flatten() == Some(&true),
            packages,
            role,
        }
    }
}

impl super::Request {
    /// Attach lazy providers only to the active command. Plain option and path queries
    /// never open manifests or start the package manager.
    pub fn complete_with_workspace(
        &self,
        command: Command,
        before: &[String],
        lookup: impl Fn(&ArgMatches, Selection) -> Vec<String> + Clone + Send + Sync + 'static,
    ) -> Vec<super::Candidate> {
        self.complete_with(command, before, |command, matches| {
            let Some((name, args)) = matches.subcommand() else {
                return command;
            };
            if command.find_subcommand(name).is_none() {
                return command;
            }
            let args = std::sync::Arc::new(args.clone());
            command.mut_subcommand(name, |child| {
                child.mut_args(|arg| {
                    let role = match (arg.get_long(), arg.get_short()) {
                        (Some("package" | "member"), Some('p')) => None,
                        (Some("example"), _) => Some(SubprojectRole::Example),
                        (Some("test-cone"), _) => Some(SubprojectRole::TestCone),
                        _ => return arg,
                    };
                    let args = args.clone();
                    let lookup = lookup.clone();
                    arg.add(ArgValueCandidates::new(move || {
                        lookup(&args, Selection::from_matches(&args, role))
                            .into_iter()
                            .map(CompletionCandidate::new)
                            .collect::<Vec<_>>()
                    }))
                })
            })
        })
    }
}
