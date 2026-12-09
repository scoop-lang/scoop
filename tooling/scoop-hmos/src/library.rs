use std::{fs, path::PathBuf, process::Command};

use anyhow::{Context, Result, ensure};
use clap::Args;

use crate::{build::Profile, tools};

#[derive(Args)]
pub struct Library {
    #[arg(long)]
    manifest: PathBuf,
    #[arg(long)]
    project_dir: PathBuf,
    #[arg(long)]
    module_dir: PathBuf,
    #[arg(long)]
    native_sysroot: PathBuf,
    #[arg(long, value_enum)]
    profile: Profile,
    #[arg(long)]
    abi: String,
}

impl Library {
    pub fn execute(self) -> Result<()> {
        ensure!(
            self.abi == "arm64-v8a",
            "HarmonyOS target requires arm64-v8a, got {}",
            self.abi
        );
        let local = tools::Local::load(&self.project_dir)?;
        let scoop = local.scoop()?;
        let mut command = Command::new(&scoop);
        command
            .arg("build")
            .arg(&self.manifest)
            .args([
                "--target",
                "aarch64-unknown-linux-ohos",
                "--profile",
                self.profile.name(),
            ])
            .arg("--native-sysroot")
            .arg(&self.native_sysroot)
            .arg("--target-dir")
            .arg(self.module_dir.join(".scoop").join(self.profile.name()))
            .args(["--soname", "libscoop_app.so", "-o"])
            .arg(self.module_dir.join("libs/arm64-v8a/libscoop_app.so"));
        local.configure_scoop(&mut command);
        tools::run(&mut command)?;
        let sysroot = local.scoop_sysroot.unwrap_or_else(|| {
            scoop
                .parent()
                .and_then(std::path::Path::parent)
                .unwrap_or(&scoop)
                .to_owned()
        });
        let header = sysroot.join("share/scoop/include/scoop_app.h");
        let header = if header.is_file() {
            header
        } else {
            sysroot.join("include/scoop_app.h")
        };
        let bytes = fs::read(&header)
            .with_context(|| format!("read public native-app header {}", header.display()))?;
        tools::write_file(&self.module_dir.join(".scoop/include/scoop_app.h"), &bytes)?;
        Ok(())
    }
}
