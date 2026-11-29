use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn tool() -> Command {
    Command::new(env!("CARGO_BIN_EXE_scoop-hmos"))
}

fn successful(output: Output) -> Output {
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn create(path: &Path) {
    successful(
        tool()
            .arg("new")
            .arg(path)
            .args(["--group", "dev.example", "--name", "counter"])
            .output()
            .unwrap(),
    );
}

#[test]
fn creates_a_native_app_without_sdk_and_refuses_existing_directories() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("Scoop 鸿蒙 app");
    create(&project);
    let manifest = fs::read_to_string(project.join("Cone.toml")).unwrap();
    let manifest = scoop_manifest::parse_cone_manifest(&manifest, &[]).unwrap();
    assert_eq!(
        manifest.semantic().requested_kind(),
        scoop_manifest::RequestedConeKind::NativeApp
    );
    let source = fs::read(project.join("src/app.scoop")).unwrap();
    assert!(project.join("hmos/entry/src/main/cpp/bridge.cpp").is_file());
    let generated = fs::read_to_string(project.join("hmos/scoop.generated.ts")).unwrap();
    assert!(!generated.contains(root.path().to_str().unwrap()));
    let module: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(project.join("hmos/entry/src/main/module.json5")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        module["module"]["requestPermissions"],
        serde_json::json!([])
    );
    let duplicate = tool()
        .arg("new")
        .arg(&project)
        .args(["--group", "dev.example", "--name", "counter"])
        .output()
        .unwrap();
    assert!(!duplicate.status.success());
    assert_eq!(fs::read(project.join("src/app.scoop")).unwrap(), source);
    let empty = root.path().join("empty");
    fs::create_dir(&empty).unwrap();
    assert!(
        !tool()
            .arg("new")
            .arg(empty)
            .args(["--group", "dev.example"])
            .status()
            .unwrap()
            .success()
    );
}

#[test]
fn validates_bundle_name_before_creating_the_project() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("hyphenated-name");
    let output = tool()
        .arg("new")
        .arg(&project)
        .args(["--group", "dev.example"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--bundle-id"));
    assert!(!project.exists());
    successful(
        tool()
            .arg("new")
            .arg(&project)
            .args([
                "--group",
                "dev.example",
                "--bundle-id",
                "dev.example.counter",
            ])
            .output()
            .unwrap(),
    );
}

#[test]
#[ignore = "requires SCOOP_TEST_DRIVER pointing to the matching Scoop driver"]
fn real_pm_selects_members_and_generate_preserves_author_files() {
    let driver = std::env::var_os("SCOOP_TEST_DRIVER").expect("matching Scoop driver");
    let root = tempfile::tempdir().unwrap();
    let one = root.path().join("one");
    let two = root.path().join("two");
    successful(
        tool()
            .arg("new")
            .arg(&one)
            .args([
                "--group",
                "dev.example",
                "--name",
                "counter",
                "--template",
                "ui",
            ])
            .output()
            .unwrap(),
    );
    create(&two);
    let module: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(one.join("hmos/entry/src/main/module.json5")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        module["module"]["requestPermissions"],
        serde_json::json!([{"name": "ohos.permission.VIBRATE"}])
    );
    let second_manifest = fs::read_to_string(two.join("Cone.toml")).unwrap();
    fs::write(
        two.join("Cone.toml"),
        second_manifest.replace("name = \"counter\"", "name = \"other\""),
    )
    .unwrap();
    fs::write(
        root.path().join("Cone.toml"),
        "schema = 1\n[workspace]\nmembers = [\"one\", \"two\"]\n",
    )
    .unwrap();
    let mut generate = tool();
    generate
        .env("SCOOP_EXECUTABLE", &driver)
        .arg("generate")
        .arg(&one);
    let generated = one.join("hmos/scoop.generated.ts");
    let modified = fs::metadata(&generated).unwrap().modified().unwrap();
    for file in [
        "hmos/build-profile.json5",
        "hmos/entry/hvigorfile.ts",
        "hmos/entry/src/main/module.json5",
        "hmos/entry/src/main/ets/pages/Index.ets",
        "hmos/entry/src/main/ets/HostWindow.ets",
        "hmos/entry/src/main/cpp/bridge.cpp",
        "src/app.scoop",
        "src/host.scoop",
    ] {
        let path = one.join(file);
        let original = fs::read_to_string(&path).unwrap();
        fs::write(path, format!("{original}\n// Author change\n")).unwrap();
    }
    successful(generate.output().unwrap());
    assert_eq!(
        fs::metadata(generated).unwrap().modified().unwrap(),
        modified
    );
    for file in [
        "hmos/build-profile.json5",
        "hmos/entry/hvigorfile.ts",
        "hmos/entry/src/main/module.json5",
        "hmos/entry/src/main/ets/pages/Index.ets",
        "hmos/entry/src/main/ets/HostWindow.ets",
        "hmos/entry/src/main/cpp/bridge.cpp",
        "src/app.scoop",
        "src/host.scoop",
    ] {
        assert!(
            fs::read_to_string(one.join(file))
                .unwrap()
                .ends_with("// Author change\n")
        );
    }
    let ambiguous = tool()
        .env("SCOOP_EXECUTABLE", &driver)
        .arg("generate")
        .arg(root.path())
        .output()
        .unwrap();
    assert!(!ambiguous.status.success());
    assert!(String::from_utf8_lossy(&ambiguous.stderr).contains("multiple members"));
    fs::write(two.join("Cone.toml"), "schema = 1\n[cone]\ngroup = \"dev.example\"\nname = \"library\"\nversion = \"0.1.0\"\nkind = \"library\"\n").unwrap();
    let wrong_kind = tool()
        .env("SCOOP_EXECUTABLE", driver)
        .arg("generate")
        .arg(&two)
        .output()
        .unwrap();
    assert!(!wrong_kind.status.success());
    assert!(String::from_utf8_lossy(&wrong_kind.stderr).contains("native-app"));
}
