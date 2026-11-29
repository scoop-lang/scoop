use std::{
    env, fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use clap::Args;
use scoop_identity::ConeCoordinate;

use crate::{host::HostConfig, project, tools};

#[derive(Args)]
pub struct New {
    /// New directory; it must not already exist.
    path: PathBuf,
    #[arg(long)]
    group: String,
    /// Cone name, defaults to the directory name.
    #[arg(long)]
    name: Option<String>,
    /// Application bundle identifier, defaults to <group>.<name>.
    #[arg(long)]
    bundle_id: Option<String>,
}

pub fn create(args: New) -> Result<()> {
    let directory = std::path::absolute(&args.path)?;
    let name = args
        .name
        .as_deref()
        .or_else(|| directory.file_name()?.to_str())
        .context("supply --name for a directory without a UTF-8 name")?;
    let coordinate = ConeCoordinate::new(&args.group, name, "0.1.0")?;
    let group = coordinate.group();
    let bundle = args.bundle_id.unwrap_or_else(|| format!("{group}.{name}"));
    ensure!(bundle.contains('.') && bundle.split('.').all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')),
        "invalid reverse-DNS bundle identifier {bundle:?}");
    let manifest = include_str!("../templates/Cone.toml.in")
        .replace("__GROUP__", group)
        .replace("__NAME__", name);
    scoop_manifest::parse_cone_manifest(&manifest, &[])?;
    // Escaped identifiers cover keywords and hyphenated coordinate segments.
    let package = group
        .split('.')
        .map(|s| format!("`{s}`"))
        .collect::<Vec<_>>()
        .join(".");
    let config = include_str!("../templates/App.xcconfig")
        .replace("__BUNDLE_ID__", &bundle)
        .replace("__DISPLAY_NAME__", name);
    let source = include_str!("../templates/app.scoop").replace("__PACKAGE__", &package);
    let scene = include_str!("../templates/ios.scoop").replace("__PACKAGE__", &package);
    let local = local_settings()?;
    let parent = directory
        .parent()
        .context("destination must name a new directory")?;
    fs::create_dir_all(parent)?;
    ensure!(
        !directory.try_exists()?,
        "project already exists: {}",
        directory.display()
    );
    let staging = tempfile::tempdir_in(parent)?;
    let candidate = staging.path().join("project");
    let ios = candidate.join("ios");
    for (relative, contents) in [
        ("Cone.toml", manifest.as_str()),
        ("src/app.scoop", source.as_str()),
        ("src/ios.scoop", scene.as_str()),
        ("ios/App.xcconfig", config.as_str()),
        ("ios/Info.plist", include_str!("../templates/Info.plist")),
        (
            "ios/Host/AppDelegate.swift",
            include_str!("../templates/AppDelegate.swift"),
        ),
        (
            "ios/Host/SceneDelegate.swift",
            include_str!("../templates/SceneDelegate.swift"),
        ),
        (
            "ios/Host/Assets.xcassets/Contents.json",
            "{\n  \"info\": { \"author\": \"xcode\", \"version\": 1 }\n}\n",
        ),
        ("ios/Bridge/AppApi.h", include_str!("../templates/AppApi.h")),
        (".gitignore", "/target/\n/ios/Local.xcconfig\nxcuserdata/\n"),
    ] {
        tools::write_file(&candidate.join(relative), contents.as_bytes())?;
    }
    if !local.is_empty() {
        tools::write_file(&ios.join("Local.xcconfig"), local.as_bytes())?;
    }
    project::generate(&candidate.join("Cone.toml"), &ios, &HostConfig::default())?;
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    renameat_with(CWD, &candidate, CWD, &directory, RenameFlags::NOREPLACE)
        .with_context(|| format!("publish new project {}", directory.display()))?;
    println!("{}", directory.join("ios/App.xcodeproj").display());
    Ok(())
}

fn local_settings() -> Result<String> {
    let root = tools::root()?;
    let mut local = String::new();
    let home = env::var_os("HOME").context("HOME is unset")?;
    if root != Path::new(&home).join(".scoop") {
        setting(&mut local, "SCOOP_TOOLCHAIN_ROOT", &root)?;
    }
    for key in ["SCOOP_SYSROOT", "SCOOP_EXECUTABLE", "LLVM_SYS_221_PREFIX"] {
        if let Some(value) = env::var_os(key) {
            setting(&mut local, key, &std::path::absolute(value)?)?;
        }
    }
    Ok(local)
}

fn setting(text: &mut String, key: &str, path: &Path) -> Result<()> {
    use std::fmt::Write;
    let value = path
        .to_str()
        .context("Xcode build setting path must be UTF-8")?;
    ensure!(!value.contains(['\n', '\r']), "{key} contains a line break");
    writeln!(text, "{key} = {value}")?;
    Ok(())
}
