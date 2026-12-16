use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::Path,
    process::{Command, Output},
};

fn write(file: &Path, contents: &str) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, contents).unwrap();
}

fn pm(directory: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_scoop-pm"))
        .args(["package", "-p", "org.example:draw"])
        .arg("--package-cache-dir")
        .arg(directory.join("cache"))
        .args(args)
        .current_dir(directory)
        .output()
        .unwrap()
}
fn success(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}
fn contents(archive: &Path) -> BTreeMap<String, Vec<u8>> {
    let input = zstd::Decoder::new(fs::File::open(archive).unwrap()).unwrap();
    let mut entries = BTreeMap::new();
    for entry in tar::Archive::new(input).entries().unwrap() {
        let mut entry = entry.unwrap();
        if entry.header().entry_type().is_file() {
            let path = entry.path().unwrap().to_string_lossy().replace('\\', "/");
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            entries.insert(path, bytes);
        }
    }
    entries
}

#[test]
fn publication_preserves_bare_requirements_and_explicit_registries() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    write(
        &root.join("Cone.toml"),
        r#"schema=1
[cone]
group="org.example"
name="draw"
version="1.0.0"
kind="library"
[dependencies]
"org.example:codec"="1.0.0"
"org.example:explicit"={version="1.0.0",registry="https://private.example/"}
"#,
    );
    write(&root.join("src/value.scoop"), "package draw");
    let output = Command::new(env!("CARGO_BIN_EXE_scoop-pm"))
        .args(["package", "--offline"])
        .env("HOME", root)
        .env("XDG_CONFIG_HOME", root)
        .env("APPDATA", root)
        .arg("--package-cache-dir")
        .arg(root.join("cache"))
        .current_dir(root)
        .output()
        .unwrap();
    success(output);
    let files = contents(&root.join("target/package/org.example/draw/1.0.0.tar.zst"));
    let manifest: toml::Table = std::str::from_utf8(&files["Cone.toml"])
        .unwrap()
        .parse()
        .unwrap();
    let deps = &manifest["dependencies"];
    assert!(deps["org.example:codec"].get("registry").is_none());
    assert_eq!(deps["org.example:codec"]["version"].as_str(), Some("1.0.0"));
    assert_eq!(
        deps["org.example:explicit"]["registry"].as_str(),
        Some("https://private.example/")
    );
}

#[test]
fn package_splits_targets_expands_declarations_and_maps_vendor_inputs() {
    let work = tempfile::tempdir().unwrap();
    let root = work.path();
    write(
        &root.join("Cone.toml"),
        "schema=1\n[workspace]\nmembers=['draw','helper']\n[workspace.cone]\ngroup='org.example'\nversion='1.2.0'\nlicense='MIT'\nauthors=[{name='Team',url='https://team.example'},{name='Alex',email='alex@example.org'}]\nhomepage='https://example.org'\ndocumentation='https://example.org/docs'\n[registry]\ndefault='https://packages.example.org/'\n[workspace.dependencies]\n'org.example:helper'={path='helper',version='^1.0.0'}\n",
    );
    write(
        &root.join("helper/Cone.toml"),
        "schema=1\n[cone]\ngroup='org.example'\nname='helper'\nversion='1.0.1'\nkind='library'\n",
    );
    let cone = root.join("draw/Cone.toml");
    let manifest = r#"schema=1
[cone]
group={workspace=true}
name='draw'
version={workspace=true}
license={workspace=true}
authors={workspace=true}
homepage={workspace=true}
documentation={workspace=true}
keywords=['绘图','draw']
categories=['graphics','ui']
long-description='# Drawing'
kind='library'
supported-targets=['aarch64-apple-ios','aarch64-apple-ios-sim']
[dependencies]
'org.example:helper'={workspace=true}
[test-dependencies]
'org.example:tests'={version='1.0.0', when={os='ios'}}
[native]
include=['../vendor']
c_flags=['-I../vendor','-include','../vendor/header.h']
[[native.sources]]
path='../vendor/backend.c'
[[native.libraries]]
name='draw'
kind='static'
files={'aarch64-apple-ios'='device.a','aarch64-apple-ios-sim'='sim.a'}
[[publish.files]]
from='../vendor'
to='vendor/headers'
"#;
    write(&cone, manifest);
    for (name, bytes) in [
        ("draw/device.a", "device"),
        ("draw/sim.a", "sim"),
        ("draw/src/value.scoop", "package draw"),
        ("vendor/backend.c", ""),
        ("vendor/header.h", ""),
        ("draw/target/old", "excluded"),
    ] {
        write(&root.join(name), bytes);
    }
    let listed = success(pm(root, &["--list"]));
    assert!(listed.contains("aarch64-apple-ios-sim.tar.zst"));
    assert!(!root.join("target/package").exists());
    success(pm(root, &[]));
    let output = root.join("target/package/org.example/draw");
    let source = output.join("1.2.0.tar.zst");
    let bytes = fs::read(&source).unwrap();
    success(pm(root, &[]));
    assert_eq!(bytes, fs::read(&source).unwrap());
    let custom = root.join("draw/custom/package/org.example/draw/1.2.0.tar.zst");
    for _ in 0..2 {
        success(pm(root, &["--target-dir", "draw/custom"]));
        assert_eq!(bytes, fs::read(&custom).unwrap());
    }
    let shared = contents(&source);
    assert_eq!(
        shared.keys().cloned().collect::<Vec<_>>(),
        [
            "Cone.toml",
            "src/value.scoop",
            "vendor/headers/backend.c",
            "vendor/headers/header.h"
        ]
    );
    let config: toml::Table =
        toml::from_str(std::str::from_utf8(&shared["Cone.toml"]).unwrap()).unwrap();
    assert_eq!(config["cone"]["license"].as_str(), Some("MIT"));
    let cone_table = &config["cone"];
    assert_eq!(
        cone_table["authors"][1]["email"].as_str(),
        Some("alex@example.org")
    );
    assert_eq!(
        cone_table["authors"][0]["url"].as_str(),
        Some("https://team.example")
    );
    assert_eq!(cone_table["keywords"][0].as_str(), Some("绘图"));
    assert_eq!(cone_table["categories"][1].as_str(), Some("ui"));
    assert_eq!(cone_table["homepage"].as_str(), Some("https://example.org"));
    assert_eq!(
        cone_table["documentation"].as_str(),
        Some("https://example.org/docs")
    );
    assert_eq!(cone_table["long-description"].as_str(), Some("# Drawing"));
    assert_eq!(
        config["dependencies"]["org.example:helper"]["registry"].as_str(),
        Some("https://packages.example.org/")
    );
    assert_eq!(
        config["test-dependencies"]["org.example:tests"]["when"]["os"][0].as_str(),
        Some("ios")
    );
    assert_eq!(
        config["native"]["sources"][0]["path"].as_str(),
        Some("vendor/headers/backend.c")
    );
    assert_eq!(
        config["native"]["c_flags"][1].as_str(),
        Some("vendor/headers")
    );
    for (target, path) in [
        ("aarch64-apple-ios", "device.a"),
        ("aarch64-apple-ios-sim", "sim.a"),
    ] {
        let files = contents(&output.join(format!("1.2.0/{target}.tar.zst")));
        assert_eq!(files.keys().cloned().collect::<Vec<_>>(), [path]);
    }
    write(
        &cone,
        &format!("{manifest}\n[publish]\nexclude=['sim.a']\n"),
    );
    let failed = pm(root, &[]);
    assert!(!failed.status.success());
    let diagnostic = String::from_utf8_lossy(&failed.stderr);
    assert!(
        diagnostic.contains("aarch64-apple-ios-sim") && diagnostic.contains("sim.a"),
        "{diagnostic}"
    );
    assert_eq!(bytes, fs::read(source).unwrap());
}
