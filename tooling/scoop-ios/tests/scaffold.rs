use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn create(path: &Path, group: &str, name: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_scoop-ios"))
        .arg("new")
        .arg(path)
        .args(["--group", group, "--name", name])
        .output()
        .unwrap()
}

#[test]
fn creates_a_runnable_project_without_xcode_or_a_build() {
    let temporary = tempfile::tempdir().unwrap();
    let project = temporary.path().join("Counter Demo");
    let output = create(&project, "dev.my-team", "counter");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let manifest = fs::read_to_string(project.join("Cone.toml")).unwrap();
    assert!(manifest.contains("kind = \"native-app\""));
    assert!(manifest.contains("\"scoop:scoop.ui.style.liquidglass\""));
    assert!(manifest.contains("[tool.ios]\nhost-features = []"));
    assert!(project.join("ios/Host/AppDelegate.swift").is_file());
    assert!(project.join("ios/Host/SceneDelegate.swift").is_file());
    let scene_host =
        fs::read_to_string(project.join("ios/Generated/ScoopSceneHost.swift")).unwrap();
    assert!(!scene_host.contains("openURLContexts contexts:"));
    assert!(!scene_host.contains("options.notificationResponse"));
    assert!(
        fs::read_to_string(project.join("ios/App.xcconfig"))
            .unwrap()
            .contains("dev.my-team.counter")
    );
    let pbx = fs::read_to_string(project.join("ios/App.xcodeproj/project.pbxproj")).unwrap();
    assert!(pbx.contains("xcode-framework"));
    assert!(!pbx.contains(project.to_str().unwrap()));
    assert!(
        project
            .join("ios/App.xcodeproj/xcshareddata/xcschemes/App.xcscheme")
            .is_file()
    );
    assert!(!project.join("Cone.lock").exists());
    fs::write(project.join("src/app.scoop"), "user edit").unwrap();
    assert!(!create(&project, "dev.example", "counter").status.success());
    assert_eq!(
        fs::read_to_string(project.join("src/app.scoop")).unwrap(),
        "user edit"
    );
}

#[test]
fn invalid_identity_or_bundle_id_does_not_create_the_destination() {
    let temporary = tempfile::tempdir().unwrap();
    let dest = temporary.path().join("counter");
    assert!(!create(&dest, "dev.EXAMPLE", "counter").status.success());
    let output = Command::new(env!("CARGO_BIN_EXE_scoop-ios"))
        .arg("new")
        .arg(&dest)
        .args(["--group", "dev.example", "--bundle-id", "bad/value"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!dest.exists());
}
