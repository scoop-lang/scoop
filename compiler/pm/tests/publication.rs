use scoop_pm::publish::registry;
use std::{
    fs,
    path::{Path, PathBuf},
};
use tempfile::tempdir;

fn archive(path: &Path, name: &str, bytes: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let encoder = zstd::Encoder::new(fs::File::create(path).unwrap(), 1).unwrap();
    let mut tar = tar::Builder::new(encoder);
    let mut header = tar::Header::new_gnu();
    header.set_mode(0o644);
    header.set_size(bytes.len() as u64);
    header.set_cksum();
    tar.append_data(&mut header, name, bytes).unwrap();
    tar.into_inner().unwrap().finish().unwrap();
}

fn source(directory: &Path, version: &str, native: bool) -> PathBuf {
    let mut manifest = format!(
        "schema=1\n[cone]\ngroup='org.example'\nname='draw'\nkind='library'\nversion='{version}'\n"
    );
    if native {
        manifest.push_str("supported-targets=['aarch64-apple-ios','aarch64-apple-ios-sim']\n[[native.libraries]]\nname='draw'\nkind='static'\n[native.libraries.files]\naarch64-apple-ios='device/libdraw.a'\naarch64-apple-ios-sim='sim/libdraw.a'\n");
    }
    let path = directory.join(format!("{version}.tar.zst"));
    archive(&path, "Cone.toml", manifest.as_bytes());
    path
}

#[test]
fn init_does_not_publish_config_without_the_catalog_lock() {
    let work = tempdir().unwrap();
    let root = work.path();
    // A directory at the lock path prevents opening the lock file on every host.
    fs::create_dir_all(root.join(".scoop/locks/catalog.lock")).unwrap();

    registry::init(root).unwrap_err();
    assert!(!root.join("config.json").try_exists().unwrap());
    assert!(!root.join("packages.json").try_exists().unwrap());
}

#[test]
fn add_waits_for_both_targets_and_check_preserves_old_archives() {
    let work = tempdir().unwrap();
    let public = work.path().join("public");
    let baseline = work.path().join("baseline");
    for root in [&public, &baseline] {
        registry::init(root).unwrap();
    }
    let old = source(work.path(), "1.0.0", false);
    for root in [&public, &baseline] {
        registry::add(root, &old).unwrap();
    }
    let index = public.join("packages/org.example/draw.json");
    let initial = fs::read(&index).unwrap();
    let new = source(work.path(), "1.1.0", true);
    archive(
        &work.path().join("1.1.0/aarch64-apple-ios.tar.zst"),
        "device/libdraw.a",
        b"device",
    );
    assert!(
        registry::add(&public, &new)
            .unwrap_err()
            .to_string()
            .contains("aarch64-apple-ios-sim")
    );
    assert_eq!(initial, fs::read(&index).unwrap());
    let sim = work.path().join("1.1.0/aarch64-apple-ios-sim.tar.zst");
    archive(&sim, "device/libdraw.a", b"device");
    assert!(registry::add(&public, &new).is_err());
    archive(&sim, "sim/libdraw.a", b"sim");
    let coordinate = registry::add(&public, &new).unwrap();
    assert!(registry::add(&public, &new).is_err());
    registry::yank(&public, &coordinate, true).unwrap();
    let mut built = Vec::new();
    registry::check_target(
        &public,
        &baseline,
        Some("aarch64-apple-ios-sim"),
        |coordinate, cone| {
            built.push(coordinate.clone());
            assert_eq!(fs::read(cone.join("sim/libdraw.a")).unwrap(), b"sim");
            assert!(!cone.join("device/libdraw.a").exists());
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(built, std::slice::from_ref(&coordinate));
    registry::yank(&public, &coordinate, false).unwrap();
    let previous = public.join("archives/org.example/draw/1.0.0.tar.zst");
    let mut bytes = fs::read(&previous).unwrap();
    bytes[0] ^= 1;
    fs::write(&previous, bytes).unwrap();
    assert!(
        registry::check(&public, &baseline)
            .unwrap_err()
            .to_string()
            .contains("changed archive")
    );
}

#[test]
fn concurrently_adding_versions_preserves_both() {
    let work = tempdir().unwrap();
    let root = work.path().join("public");
    registry::init(&root).unwrap();
    let sources = ["1.0.0", "1.0.1"].map(|v| source(work.path(), v, false));
    std::thread::scope(|scope| {
        for source in &sources {
            scope.spawn(|| registry::add(&root, source).unwrap());
        }
    });
    let index: scoop_pm::sources::registry::RegistryIndex =
        serde_json::from_slice(&fs::read(root.join("packages/org.example/draw.json")).unwrap())
            .unwrap();
    assert_eq!(
        index
            .versions
            .iter()
            .map(|v| v.version.as_str())
            .collect::<Vec<_>>(),
        ["1.0.0", "1.0.1"]
    );
}
