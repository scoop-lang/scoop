use std::process::ExitCode;

use clap::Parser;
use scoop::{BuildFailure, BuildFailurePhase};

mod args;
mod build;
mod check;
mod clean;
mod commands;
mod completion;
mod doc;
mod external;
mod format;
mod install;
mod native;
mod new;
mod package_manager;
mod paths;
mod presentation;
mod run;
mod test_run;
mod test_selection;

use args::{Cli, MessageFormat};
use presentation::Reporter;

pub(super) fn main() -> ExitCode {
    scoop_toolchain::completion::serve_with(completion::query);
    let arguments = args::with_single_file_arguments(std::env::args_os().collect());
    let cli = match Cli::try_parse_from(&arguments) {
        Ok(cli) => cli,
        Err(error) => {
            if !error.use_stderr() {
                let _ = error.print();
                return ExitCode::SUCCESS;
            }
            let json = arguments
                .iter()
                .take_while(|arg| *arg != "--")
                .collect::<Vec<_>>();
            if json.iter().any(|arg| *arg == "--message-format=json")
                || json
                    .windows(2)
                    .any(|pair| pair[0] == "--message-format" && pair[1] == "json")
            {
                let _ = Reporter(MessageFormat::Json).failure(&BuildFailure::tool(
                    scoop_source::DiagnosticCode::E2001,
                    BuildFailurePhase::Request,
                    error,
                ));
            } else {
                let _ = error.print();
            }
            return ExitCode::from(2);
        }
    };
    let reporter = Reporter(cli.command.message_format());
    let initialized = if matches!(
        cli.command,
        args::Command::Build(_) | args::Command::Install(_)
    ) {
        scoop_process::initialize_build(matches!(reporter.0, MessageFormat::Human))
    } else {
        scoop_process::initialize()
    };
    if let Err(error) = initialized {
        let _ = reporter.failure(&BuildFailure::tool(
            scoop_source::DiagnosticCode::E2201,
            BuildFailurePhase::Request,
            error,
        ));
        return ExitCode::FAILURE;
    }
    match commands::execute(
        cli.command,
        cli.sysroot,
        cli.package_manager,
        cli.enable_gc_stress,
        cli.enable_startup_stats,
        &reporter,
    ) {
        Ok(commands::CommandOutcome::Complete(success)) => {
            scoop_process::finish_interruption();
            if success {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Ok(commands::CommandOutcome::Child(status)) => scoop_process::exit_with_status(status),
        Err(error) => {
            scoop_process::finish_interruption();
            let _ = reporter.failure(&error);
            ExitCode::FAILURE
        }
    }
}
