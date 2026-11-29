use std::process::ExitCode;

use anyhow::Result;
use clap::{Parser, Subcommand};

mod build;
mod device;
mod library;
mod project;
mod scaffold;
mod templates;
mod tools;

#[derive(Parser)]
#[command(
    name = "scoop hmos",
    version,
    about = "Create and build Scoop HarmonyOS applications"
)]
struct Cli {
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Create a native-app Cone and its HarmonyOS host project; no SDK is needed.
    New(scaffold::New),
    /// Update Scoop integration in an existing HarmonyOS host project.
    Generate(project::Location),
    /// Build the HarmonyOS project with Hvigor and print the resulting HAP path.
    Build(build::Build),
    /// Build, install and launch the application using HDC.
    Run(device::Run),
    #[command(hide = true)]
    HvigorLibrary(library::Library),
}

fn execute() -> Result<()> {
    match Cli::parse().command {
        Action::New(args) => scaffold::create(args),
        Action::Generate(location) => {
            let (manifest, directory) = location.resolve()?;
            project::generate(&manifest, &directory)?;
            println!("{}", directory.display());
            Ok(())
        }
        Action::Build(args) => {
            println!("{}", args.execute()?.hap.display());
            Ok(())
        }
        Action::Run(args) => args.execute(),
        Action::HvigorLibrary(args) => args.execute(),
    }
}

fn main() -> ExitCode {
    match execute() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("scoop-hmos: {error:#}");
            ExitCode::FAILURE
        }
    }
}
