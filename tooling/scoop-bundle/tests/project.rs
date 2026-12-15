#![cfg(unix)]

use std::{fs, os::unix::fs::PermissionsExt, process::Command};

use scoop_protocol::{HostPathCarrier, package::PACKAGE_PROTOCOL_VERSION};
use serde_json::{Value, json};

#[test]
fn project_build_reports_progress_before_exiting_and_keeps_bundle_stdout_clean() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let directory = HostPathCarrier::from_path(root).unwrap();
    let members = json!({
        "format": PACKAGE_PROTOCOL_VERSION,
        "root": directory,
        "members": [{
            "coordinate": "example:app:1.0.0", "kind": "executable", "selected": true,
            "path": ".", "directory": directory, "manifest": HostPathCarrier::from_path(&root.join("Cone.toml")).unwrap(),
            "sources": "Default", "test_sources": "Default", "subprojects": [], "metadata": {},
            "tool": {"bundle": {"toml": "schema = 1\nidentifier = 'dev.example.app'\n", "span": {"start": 0, "end": 1}}}
        }]
    });
    fs::write(root.join("members.json"), members.to_string()).unwrap();
    let driver = root.join("scoop");
    // The child checks the caller's log before exiting. A buffered replay would
    // miss this check even if it produced identical output after the build.
    fs::write(
        &driver,
        r#"#!/bin/sh
set -eu
echo " $* " | grep -q ' -p example:app '
if [ "$3" = pm ]; then exec cat members.json; fi
test "$3" = build
echo " $* " | grep -q ' --result-json '
echo 'Compiling example:app:1.0.0' >&2
grep -q '^Compiling example:app:1.0.0$' progress.log
echo 'error[E0501]: type mismatch' >&2
exit 1
"#,
    )
    .unwrap();
    fs::set_permissions(&driver, fs::Permissions::from_mode(0o755)).unwrap();
    let log = root.join("progress.log");
    let output = Command::new(env!("CARGO_BIN_EXE_scoop-bundle"))
        .current_dir(root)
        .arg("--scoop")
        .arg(driver)
        .args(["-p", "example:app", "--message-format", "json"])
        .stderr(fs::File::create(&log).unwrap())
        .output()
        .unwrap();
    let stderr = fs::read_to_string(log).unwrap();
    assert!(!output.status.success());
    assert!(
        stderr.starts_with("Compiling example:app:1.0.0\nerror[E0501]: type mismatch\n"),
        "{stderr}"
    );
    let record: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(record["kind"], "bundle-error");
    assert!(
        record["message"]
            .as_str()
            .unwrap()
            .contains("Scoop build failed")
    );
}
