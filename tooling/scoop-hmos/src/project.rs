use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{Context, Result, ensure};
use clap::Args;
use scoop_manifest::RequestedConeKind;
use scoop_protocol::package::{PACKAGE_PROTOCOL_VERSION, PackageMembersV1};

use crate::tools;

#[derive(Args)]
pub struct Location {
    /// Native-app member directory or Cone.toml; defaults to the current member.
    pub input: Option<PathBuf>,
    /// HarmonyOS host directory relative to the member directory (default: hmos).
    #[arg(long)]
    pub project_dir: Option<PathBuf>,
}

impl Location {
    pub fn resolve(&self) -> Result<(PathBuf, PathBuf)> {
        let mut command = Command::new(tools::driver()?);
        command.args(["pm", "--diagnostic-format", "human", "members", "--json"]);
        command.args(&self.input).stderr(Stdio::inherit());
        let result = command.output().context("run scoop pm members")?;
        ensure!(
            result.status.success(),
            "member selection failed ({})",
            result.status
        );
        let members: PackageMembersV1 =
            serde_json::from_slice(&result.stdout).context("read scoop pm members JSON")?;
        ensure!(
            members.format == PACKAGE_PROTOCOL_VERSION,
            "use matching scoop and scoop-hmos tools"
        );
        let mut selected = members.members.into_iter().filter(|member| member.selected);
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
            .join(self.project_dir.as_deref().unwrap_or(Path::new("hmos")));
        Ok((member.manifest.to_path_buf()?, directory))
    }
}

pub fn generate(manifest: &Path, directory: &Path) -> Result<()> {
    for input in [
        "build-profile.json5",
        "AppScope/app.json5",
        "entry/hvigorfile.ts",
        "entry/src/main/module.json5",
        "entry/src/main/cpp/AppApi.h",
        "entry/src/main/cpp/CMakeLists.txt",
    ] {
        let path = directory.join(input);
        ensure!(
            path.is_file(),
            "missing HarmonyOS host input {}",
            path.display()
        );
    }
    let relative = pathdiff::diff_paths(
        dunce::canonicalize(manifest)?,
        dunce::canonicalize(directory)?,
    )
    .context("Cone and HarmonyOS project must use the same filesystem volume")?;
    let relative = relative
        .to_str()
        .context("HarmonyOS project paths must be UTF-8")?;
    let generated = include_str!("../templates/scoop.generated.ts")
        .replace("__CONE_MANIFEST_JSON__", &serde_json::to_string(relative)?);
    tools::write_file(&directory.join("scoop.generated.ts"), generated.as_bytes())
}
