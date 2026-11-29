use std::{path::PathBuf, process::ExitCode};

use anyhow::Result;
use clap::{Parser, Subcommand};

mod framework;
mod host;
mod project;
mod scaffold;
mod tools;
mod xcode;

#[derive(Parser)]
#[command(
    name = "scoop ios",
    version,
    about = "Create and build Scoop iOS applications with Xcode"
)]
struct Cli {
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Create a native-app Cone and its runnable Xcode project.
    New(scaffold::New),
    /// Generate the Xcode project and scene host selected by [tool.ios].host-features.
    Generate(project::Location),
    /// Build the generated Xcode scheme and print its application path.
    Build(xcode::Build),
    /// Build, install and launch the application on the selected destination.
    Run(xcode::Run),
    #[command(hide = true)]
    XcodeFramework { manifest: PathBuf },
}

fn execute() -> Result<()> {
    let cli = Cli::parse();
    anyhow::ensure!(cfg!(target_os = "macos"), "scoop-ios requires macOS");
    match cli.command {
        Action::New(args) => scaffold::create(args),
        Action::Generate(location) => {
            println!("{}", location.generate()?.display());
            Ok(())
        }
        Action::Build(args) => args.execute(),
        Action::Run(args) => args.execute(),
        Action::XcodeFramework { manifest } => framework::build(&manifest),
    }
}

fn main() -> ExitCode {
    match execute() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("scoop-ios: {error:#}");
            ExitCode::FAILURE
        }
    }
}
