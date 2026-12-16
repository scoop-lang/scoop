use std::{fs, process::Command};

#[test]
fn creates_and_lists_a_virtual_workspace_without_a_toolchain() {
    let directory = tempfile::tempdir().unwrap();
    let destination = directory.path().join("project");
    let executable = env!("CARGO_BIN_EXE_scoop-pm");
    let output = Command::new(executable)
        .args(["new", "--workspace"])
        .arg(&destination)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let output = Command::new(executable)
        .args(["members", "--json"])
        .current_dir(&destination)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["members"].as_array().unwrap().len(), 0);
    let before = fs::read(destination.join("Cone.toml")).unwrap();
    let output = Command::new(executable)
        .args(["new", "--workspace"])
        .arg(&destination)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(fs::read(destination.join("Cone.toml")).unwrap(), before);
}

#[test]
fn malformed_manifest_reports_its_path_and_location() {
    let directory = tempfile::tempdir().unwrap();
    fs::write(
        directory.path().join("Cone.toml"),
        "schema = 1\n[workspace]\nmembers = ['../outside']\n",
    )
    .unwrap();
    for arguments in [
        vec!["members"],
        vec!["--diagnostic-format", "human", "members", "--json"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_scoop-pm"))
            .args(arguments)
            .current_dir(directory.path())
            .output()
            .unwrap();
        assert!(!output.status.success());
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains("Cone.toml") && error.contains("bytes") && error.contains("escape"));
    }
    for arguments in [
        vec!["members", "--json"],
        vec!["members", "--diagnostic-format", "json"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_scoop-pm"))
            .args(arguments)
            .current_dir(directory.path())
            .output()
            .unwrap();
        assert!(!output.status.success());
        let error: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(
            error["version"],
            scoop_protocol::package::PACKAGE_PROTOCOL_VERSION
        );
        assert!(!error["diagnostic"].as_array().unwrap().is_empty());
    }
}

#[test]
fn members_delivers_inherited_metadata_and_each_tools_toml() {
    let directory = tempfile::tempdir().unwrap();
    fs::create_dir(directory.path().join("app")).unwrap();
    fs::create_dir(directory.path().join("lib")).unwrap();
    fs::write(
        directory.path().join("Cone.toml"),
        "schema = 1\n[workspace]\nmembers = ['app', 'lib']\n[workspace.cone]\n\
         group = 'dev.example'\nversion = '1.2.3'\nlicense = 'MIT'\nauthors = [{name='A Team'}]\n",
    )
    .unwrap();
    fs::write(
        directory.path().join("app/Cone.toml"),
        "schema = 1\n[cone]\ngroup = { workspace = true }\nname = 'app'\n\
         version = { workspace = true }\nkind = 'executable'\n\
         license = { workspace = true }\nauthors={workspace=true}\nkeywords=['项目','bundle']\ndescription = 'A bundle consumer'\n\
         [tool.bundle]\nconfig = 'packaging/Bundle.toml'\n\
         [tool.ios]\nhost-features = ['notification-response']\n\
         [tool.example.nested]\non = 2026-01-01\nlimit = inf\n",
    )
    .unwrap();
    fs::write(
        directory.path().join("lib/Cone.toml"),
        "schema = 1\n[cone]\ngroup = { workspace = true }\nname = 'lib'\n\
         version = { workspace = true }\nkind = 'library'\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_scoop-pm"))
        .args(["--diagnostic-format", "human", "members", "--json"])
        .current_dir(directory.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        result["format"],
        scoop_protocol::package::PACKAGE_PROTOCOL_VERSION
    );
    let member = &result["members"][0];
    assert_eq!(result["members"][1]["coordinate"], "dev.example:lib:1.2.3");
    assert_eq!(result["members"][1]["tool"], serde_json::json!({}));
    assert_eq!(member["coordinate"], "dev.example:app:1.2.3");
    assert_eq!(member["metadata"]["license"], "MIT");
    assert_eq!(member["metadata"]["description"], "A bundle consumer");
    assert_eq!(member["metadata"]["authors"][0]["name"], "A Team");
    assert_eq!(
        member["metadata"]["keywords"],
        serde_json::json!(["项目", "bundle"])
    );
    assert!(result["members"][1]["metadata"].get("authors").is_none());
    let table = |name: &str| {
        member["tool"][name]["toml"]
            .as_str()
            .unwrap()
            .parse::<toml::Table>()
            .unwrap()
    };
    assert_eq!(
        table("bundle")["config"].as_str(),
        Some("packaging/Bundle.toml")
    );
    assert_eq!(
        table("ios")["host-features"][0].as_str(),
        Some("notification-response")
    );
    let example = table("example");
    assert!(example["nested"]["on"].is_datetime());
    assert_eq!(example["nested"]["limit"].as_float(), Some(f64::INFINITY));
    assert!(!directory.path().join("Cone.lock").exists());
}
