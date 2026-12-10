use std::{fs, path::Path};

use scoop_process::CommandExt;
use scoop_protocol::package::{PREPARE_PROGRESS_ENV, PreparedWorkspaceV1};

use super::{
    prepare,
    registry::{index, publish},
    server::Server,
    support::*,
};

fn consumer(root: &Path, server: &Server) -> std::path::PathBuf {
    core(root);
    app(
        root,
        "app",
        &format!(
            "'org.example:library'={{version='1.0.0',registry='{}'}}",
            server.url
        ),
    );
    root.join("app")
}

#[test]
fn prepare_only_frames_progress_for_the_human_driver() {
    let server = Server::new();
    index(
        &server,
        "library",
        vec![publish(&server, "library", "1.0.0", "")],
    );
    for mode in [None, Some("plain"), Some("tty")] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let mut request = prepare::request(root, &consumer(root, &server));
        request.offline = false;
        let mut command = prepare::command(root);
        command
            .env("NO_PROXY", "127.0.0.1")
            .env("no_proxy", "127.0.0.1")
            .env_remove(PREPARE_PROGRESS_ENV);
        if let Some(mode) = mode {
            command.env(PREPARE_PROGRESS_ENV, mode);
        }
        let input = serde_json::to_vec(&request).unwrap();
        let output = command.scoop_output_with_input(&input).unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let log = String::from_utf8(output.stderr).unwrap();
        if let Some(mode) = mode {
            assert!(log.lines().all(|line| line.starts_with('\x1e')));
            assert!(log.contains("Downloading org.example:library:1.0.0"));
            assert!(log.contains("Downloaded 1 package"));
            assert_eq!(log.contains('\r'), mode == "tty");
        } else {
            assert!(log.is_empty());
        }
        let response: PreparedWorkspaceV1 = serde_json::from_slice(&output.stdout).unwrap();
        response.validate().unwrap();
        let hit = command.scoop_output_with_input(&input).unwrap();
        assert!(hit.status.success() && hit.stderr.is_empty());
        assert_eq!(hit.stdout, output.stdout);
    }
}

#[test]
fn json_output_and_json_diagnostics_suppress_download_logs() {
    let server = Server::new();
    index(
        &server,
        "library",
        vec![publish(&server, "library", "1.0.0", "")],
    );
    for args in [
        &["resolve", "--json"][..],
        &["resolve", "--diagnostic-format", "json"],
    ] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let output = pm(root, &consumer(root, &server), args);
        assert!(output.stderr.is_empty(), "{:?}", output.stderr);
        let data = success(output);
        if args.contains(&"--json") {
            serde_json::from_str::<scoop_pm::lockfile::Lockfile>(&data).unwrap();
        }
    }
}

#[test]
fn archive_failure_retains_an_old_lock_and_does_not_print_success() {
    let server = Server::new();
    let version = publish(&server, "library", "1.0.0", "");
    server.set(&format!("/{}", version.archive), b"truncated".to_vec());
    index(&server, "library", vec![version]);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let project = consumer(root, &server);
    let old = "format = 1\n[[resolutions]]\nold = 1";
    write(&project.join("Cone.lock"), old);
    let output = pm(root, &project, &["resolve"]);
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(log.contains("Downloading org.example:library:1.0.0"));
    assert!(!log.contains("Downloaded"));
    failure(output, "SHA-256 mismatch");
    assert_eq!(fs::read_to_string(project.join("Cone.lock")).unwrap(), old);
    let output = pm(root, &project, &["resolve", "--diagnostic-format", "json"]);
    prepare::failure(output, "SHA-256 mismatch");
}
