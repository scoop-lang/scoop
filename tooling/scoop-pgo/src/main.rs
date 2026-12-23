//! Native training orchestration. All compilation remains in the paired driver.
use std::process::ExitStatus;

mod args;
mod build;
mod data;
mod merge;
mod process;
mod receivers;
mod samples;
mod workflow;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() {
    scoop_toolchain::completion::serve_with(args::complete);
    match args::parse().and_then(workflow::execute) {
        Ok(Some(status)) => scoop_process::exit_with_status(status),
        Ok(None) => {}
        Err(error) => {
            eprintln!("scoop-pgo: {error}");
            std::process::exit(1);
        }
    }
}
