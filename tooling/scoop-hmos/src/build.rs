use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, ensure};
use clap::{Args, ValueEnum};
use serde::Deserialize;

use crate::{project, tools};

#[derive(Clone, Copy, ValueEnum)]
pub enum Profile {
    Debug,
    Release,
}

impl Profile {
    pub fn name(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Release => "release",
        }
    }
}

#[derive(Args)]
pub struct Build {
    #[command(flatten)]
    pub location: project::Location,
    #[arg(long, value_enum, default_value = "debug")]
    pub profile: Profile,
    /// Produce an unsigned HAP without changing the project's signing settings.
    #[arg(long)]
    pub no_sign: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Product {
    pub hap: PathBuf,
    pub hdc: PathBuf,
    pub bundle: String,
    pub ability: String,
}

impl Build {
    pub fn execute(&self) -> Result<Product> {
        let (manifest, directory) = self.location.resolve()?;
        project::generate(&manifest, &directory)?;
        let local = tools::Local::load(&directory)?;
        let sdk_tools = SdkTools::resolve(&local)?;
        tools::run(
            sdk_tools
                .command("ohpm/bin/pm-cli.js", &directory)?
                .args(["install", "--all"]),
        )?;
        let mut command = sdk_tools.command("hvigor/bin/hvigorw.js", &directory)?;
        command
            .args([
                "--mode",
                "module",
                "-p",
                "product=default",
                "-p",
                "module=entry@default",
                "-p",
            ])
            .arg(format!("buildMode={}", self.profile.name()));
        if self.no_sign {
            command
                .args(["-p", "enableSignTask=false"])
                .env("SCOOP_HMOS_NO_SIGN", "1");
        } else {
            command.env_remove("SCOOP_HMOS_NO_SIGN");
        }
        command.args(["assembleHap", "--no-daemon"]);
        let output = tools::output(&mut command)?;
        for line in output
            .lines()
            .filter(|line| !line.starts_with("SCOOP_HMOS_PRODUCT="))
        {
            println!("{line}");
        }
        let record = output
            .lines()
            .find_map(|line| line.strip_prefix("SCOOP_HMOS_PRODUCT="))
            .context(
                "Hvigor did not report the HAP; check entry/hvigorfile.ts uses scoopPlugin()",
            )?;
        let product: Product = serde_json::from_str(record).context("read Hvigor product")?;
        ensure!(
            product.hap.is_file(),
            "Hvigor did not produce {}",
            product.hap.display()
        );
        Ok(product)
    }
}

struct SdkTools {
    home: PathBuf,
    node: PathBuf,
    java: PathBuf,
}

impl SdkTools {
    fn resolve(local: &tools::Local) -> Result<Self> {
        let home = local.command_line_tools.clone().context("set SCOOP_HMOS_HOME or commandLineTools in hmos/scoop.local.json to the HarmonyOS Command Line Tools directory")?;
        let node = existing(
            &home,
            &[
                "tool/node/bin/node",
                "tool/node/node.exe",
                "tool/node/bin/node.exe",
            ],
        )?;
        let java = match env::var_os("JAVA_HOME") {
            Some(path) => PathBuf::from(path),
            None => existing(
                &home,
                &["tool/jre.app/Contents/Home", "tool/jre", "tool/jbr"],
            )?,
        };
        Ok(Self { home, node, java })
    }

    fn command(&self, entry: &str, directory: &Path) -> Result<Command> {
        let mut command = Command::new(&self.node);
        command
            .arg(self.home.join(entry))
            .current_dir(directory)
            .env("JAVA_HOME", &self.java)
            .env(
                "DEVECO_SDK_HOME",
                env::var_os("DEVECO_SDK_HOME")
                    .unwrap_or_else(|| self.home.join("sdk").into_os_string()),
            );
        let mut paths = vec![
            self.node.parent().context("node directory")?.to_owned(),
            self.java.join("bin"),
            self.home.join("ohpm/bin"),
        ];
        if let Some(value) = env::var_os("PATH") {
            paths.extend(env::split_paths(&value));
        }
        command.env("PATH", env::join_paths(paths)?);
        Ok(command)
    }
}

fn existing(root: &Path, choices: &[&str]) -> Result<PathBuf> {
    for relative in choices {
        let candidate = root.join(relative);
        if candidate.try_exists()? {
            return Ok(candidate);
        }
    }
    anyhow::bail!(
        "missing HarmonyOS host tool under {} (expected {})",
        root.display(),
        choices.join(" or ")
    )
}
