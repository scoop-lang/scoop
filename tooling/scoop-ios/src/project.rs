use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use scoop_manifest::RequestedConeKind;
use scoop_protocol::package::{PACKAGE_PROTOCOL_VERSION, PackageMembersV1};

use crate::{host::HostConfig, tools};

#[derive(Args)]
pub struct Location {
    /// Member directory or Cone.toml; defaults to selection from the current directory.
    pub input: Option<PathBuf>,
    /// Xcode host directory, relative to the member directory (default: ios).
    #[arg(long)]
    pub project_dir: Option<PathBuf>,
}

impl Location {
    pub fn generate(&self) -> Result<PathBuf> {
        let mut command = Command::new(tools::driver()?);
        command.args(["pm", "--diagnostic-format", "human", "members", "--json"]);
        command.args(&self.input);
        let result = command
            .stderr(Stdio::inherit())
            .output()
            .context("run scoop pm members")?;
        ensure!(
            result.status.success(),
            "member selection failed ({})",
            result.status
        );
        let members: PackageMembersV1 =
            serde_json::from_slice(&result.stdout).context("read scoop pm members JSON")?;
        ensure!(
            members.format == PACKAGE_PROTOCOL_VERSION,
            "use matching scoop and scoop-ios tools"
        );
        let mut selected = members.members.into_iter().filter(|m| m.selected);
        let member = selected.next().context("no selected Cone member")?;
        ensure!(
            selected.next().is_none(),
            "multiple members selected; pass one native-app member path"
        );
        ensure!(
            member.kind == RequestedConeKind::NativeApp,
            "{} requires a native-app Cone",
            member.path
        );
        let directory = member
            .directory
            .to_path_buf()?
            .join(self.project_dir.as_deref().unwrap_or(Path::new("ios")));
        let manifest = member.manifest.to_path_buf()?;
        let config = HostConfig::from_member(&manifest, member.tool.get("ios"))?;
        generate(&manifest, &directory, &config)?;
        Ok(directory.join("App.xcodeproj"))
    }
}

const PBX: &str = include_str!("../templates/project.pbxproj");
const SCHEME: &str = include_str!("../templates/App.xcscheme");
const BUILD_TARGET_ID: &str = "200000000000000000000020";

pub fn generate(manifest: &Path, directory: &Path, config: &HostConfig) -> Result<()> {
    ensure!(
        directory.join("Host").is_dir(),
        "missing UIKit host directory {}",
        directory.join("Host").display()
    );
    for input in ["App.xcconfig", "Info.plist", "Bridge/AppApi.h"] {
        let path = directory.join(input);
        ensure!(path.is_file(), "missing Xcode input {}", path.display());
    }
    let directory = fs::canonicalize(directory)?;
    let relative = pathdiff::diff_paths(fs::canonicalize(manifest)?, &directory)
        .context("cannot express the Cone path relative to the Xcode project")?;
    let relative = relative
        .to_str()
        .context("Xcode project paths must be UTF-8")?;
    // A shell literal in an OpenStep quoted string. SRCROOT is expanded separately.
    let shell_path = relative.replace('\'', "'\\''");
    let quoted = shell_path
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r");
    let project = directory.join("App.xcodeproj");
    let pbx_path = project.join("project.pbxproj");
    let previous = tools::read_optional(&pbx_path)?;
    let output = PBX.replace("__CONE_MANIFEST__", &quoted);
    if previous.as_deref() != Some(output.as_bytes()) {
        if previous.is_some() {
            let parsed = Command::new("/usr/bin/plutil")
                .args(["-convert", "json", "-o", "-"])
                .arg(&pbx_path)
                .output()?;
            let project: Option<serde_json::Value> = serde_json::from_slice(&parsed.stdout).ok();
            let target = project
                .as_ref()
                .and_then(|p| p["objects"].get(BUILD_TARGET_ID));
            if !target
                .is_some_and(|t| t["isa"] == "PBXAggregateTarget" && t["name"] == "Build Scoop")
            {
                bail!(
                    "existing project {} has no Scoop build target; move it before generating",
                    pbx_path.display()
                );
            }
        }
        tools::write_file(&pbx_path, output.as_bytes())?;
    }
    let scene_host = config.scene_host();
    for (path, contents) in [
        (project.join("xcshareddata/xcschemes/App.xcscheme"), SCHEME),
        (
            directory.join("Generated/ScoopSceneHost.swift"),
            scene_host.as_str(),
        ),
    ] {
        if tools::read_optional(&path)?.as_deref() != Some(contents.as_bytes()) {
            tools::write_file(&path, contents.as_bytes())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updates_generated_files_and_preserves_user_files_and_foreign_projects() -> Result<()> {
        let root = tempfile::tempdir()?;
        let manifest = root.path().join("Cone.toml");
        let ios = root.path().join("ios");
        let config = ios.join("App.xcconfig");
        fs::create_dir_all(ios.join("Host"))?;
        fs::create_dir(ios.join("Bridge"))?;
        fs::write(&manifest, "")?;
        fs::write(&config, "APP_DISPLAY_NAME = My App\n")?;
        fs::write(ios.join("Info.plist"), "")?;
        fs::write(ios.join("Bridge/AppApi.h"), "")?;
        let delegate = ios.join("Host/SceneDelegate.swift");
        let user_source = "final class SceneDelegate: ScoopSceneHost<MySceneEvents> {}\n";
        fs::write(&delegate, user_source)?;

        let config_default = HostConfig::default();
        generate(&manifest, &ios, &config_default)?;
        let project = ios.join("App.xcodeproj");
        let pbx = project.join("project.pbxproj");
        let schemes = project.join("xcshareddata/xcschemes");
        let original = fs::read_to_string(&pbx)?;
        let modified = fs::metadata(&pbx)?.modified()?;
        let source = ios.join("Generated/ScoopSceneHost.swift");
        let baseline = fs::read_to_string(&source)?;
        let both: HostConfig =
            toml::from_str("host-features = ['open-url', 'notification-response']")?;
        generate(&manifest, &ios, &both)?;
        assert_ne!(fs::read_to_string(&source)?, baseline);
        let feature_modified = fs::metadata(&source)?.modified()?;
        generate(&manifest, &ios, &both)?;
        assert_eq!(fs::metadata(&source)?.modified()?, feature_modified);
        generate(&manifest, &ios, &config_default)?;
        assert_eq!(fs::read_to_string(&source)?, baseline);
        assert_eq!(fs::metadata(&pbx)?.modified()?, modified);

        fs::write(&pbx, format!("{original}\n"))?;
        fs::write(schemes.join("App.xcscheme"), "outdated scheme")?;
        fs::write(schemes.join("Custom.xcscheme"), "user scheme")?;
        generate(&manifest, &ios, &config_default)?;
        assert_eq!(fs::read_to_string(&pbx)?, original);
        assert_eq!(fs::read_to_string(schemes.join("App.xcscheme"))?, SCHEME);
        assert_eq!(
            fs::read_to_string(schemes.join("Custom.xcscheme"))?,
            "user scheme"
        );
        assert_eq!(fs::read_to_string(config)?, "APP_DISPLAY_NAME = My App\n");
        assert_eq!(fs::read_to_string(delegate)?, user_source);

        let foreign_project = "{ objects = {}; }";
        fs::write(&pbx, foreign_project)?;
        let error = generate(&manifest, &ios, &both).unwrap_err();
        assert!(error.to_string().contains("has no Scoop build target"));
        assert_eq!(fs::read_to_string(&pbx)?, foreign_project);
        assert_eq!(fs::read_to_string(source)?, baseline);
        Ok(())
    }
}
