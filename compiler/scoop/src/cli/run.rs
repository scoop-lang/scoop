use std::ffi::OsString;
use std::path::Path;
use std::process::ExitStatus;

use scoop::{BuildFailure, BuildFailurePhase, BuildResult};

#[test]
fn a_failed_launch_reports_both_platforms_and_the_os_error() {
    let root = tempfile::tempdir().unwrap();
    let executable = root.path().join("not-built");
    let failure = program(
        &executable,
        &executable,
        &[],
        root.path(),
        "x86_64-w64-windows-llvm-mingw-ucrt",
    )
    .unwrap_err();
    let message = failure.to_string();
    assert!(
        message.contains("x86_64-w64-windows-llvm-mingw-ucrt on host "),
        "{message}"
    );
    assert!(message.contains(std::env::consts::ARCH), "{message}");
    assert!(message.contains("os error"), "{message}");
}

pub(super) fn program(
    executable: &Path,
    output: &Path,
    args: &[OsString],
    cwd: &Path,
    triple: &str,
) -> BuildResult<ExitStatus> {
    if triple == scoop_target_data::WASM32_GC.canonical {
        use scoop_process::CommandExt;
        const RUNNER: &str = concat!(
            include_str!("../../../../runtime/wasm/host.mjs"),
            "\n",
            include_str!("../../../../runtime/wasm/load.mjs"),
            "\n",
            include_str!("../../../../runtime/wasm/node.mjs")
        );
        let mut command = std::process::Command::new("node");
        command
            .args(["--input-type=module", "--eval", RUNNER, "--"])
            .arg(executable)
            .arg(output)
            .args(args)
            .current_dir(cwd);
        return command
            .scoop_spawn()
            .and_then(|mut child| child.wait())
            .map_err(|error| {
                BuildFailure::tool(
                    scoop_source::DiagnosticCode::E2204,
                    BuildFailurePhase::Run,
                    format!("cannot run {triple} with Node.js: {error}"),
                )
            });
    }
    let failure = |error| {
        BuildFailure::tool(
            scoop_source::DiagnosticCode::E2204,
            BuildFailurePhase::Run,
            scoop_toolchain::execution_error(triple, error),
        )
    };
    #[cfg(windows)]
    {
        scoop_process::run_program(executable, output, args, cwd).map_err(failure)
    }
    #[cfg(not(windows))]
    {
        use scoop_process::CommandExt;
        use std::process::{Command, Stdio};
        let mut command = Command::new(executable);
        command
            .args(args)
            .current_dir(cwd)
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.arg0(output);
        }
        let mut child = command.scoop_spawn().map_err(failure)?;
        let status = child.wait().map_err(failure)?;
        drop(child);
        Ok(status)
    }
}
