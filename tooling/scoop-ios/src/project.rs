use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use scoop_manifest::RequestedConeKind;
use scoop_protocol::package::{PACKAGE_PROTOCOL_VERSION, PackageMembersV1};

use crate::tools;

#[derive(Args)]
pub struct Location {
    /// Member directory or Cone.toml; defaults to selection from the current directory.
    pub input: Option<PathBuf>,
    /// Xcode host directory, relative to the member directory (default: ios).
    #[arg(long)]
    pub project_dir: Option<PathBuf>,
}

impl Location {
    pub fn resolve(&self) -> Result<(PathBuf, PathBuf)> {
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
        Ok((member.manifest.to_path_buf()?, directory))
    }
}

const PBX: &str = include_str!("../templates/project.pbxproj");
const SCHEME: &str = include_str!("../templates/App.xcscheme");
const BUILD_TARGET_ID: &str = "200000000000000000000020";

pub fn generate(manifest: &Path, directory: &Path) -> Result<()> {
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
    let scheme = project.join("xcshareddata/xcschemes/App.xcscheme");
    if tools::read_optional(&scheme)?.as_deref() != Some(SCHEME.as_bytes()) {
        tools::write_file(&scheme, SCHEME.as_bytes())?;
    }
    Ok(())
}
