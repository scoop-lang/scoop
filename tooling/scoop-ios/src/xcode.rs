use std::{
    ffi::OsString,
    path::PathBuf,
    process::{Command, Stdio},
};

use anyhow::{Context, Result, ensure};
use clap::{Args, ValueEnum};
use serde::Deserialize;

use crate::{project::Location, tools};

#[derive(Clone, Copy, ValueEnum)]
enum Sdk {
    Simulator,
    Device,
}

#[derive(Args)]
pub struct Build {
    #[command(flatten)]
    project: Options,
    /// Build for a generic arm64 simulator or iOS device.
    #[arg(long, value_enum, default_value = "simulator")]
    sdk: Sdk,
    /// Build without development signing (for example, a generic device build).
    #[arg(long)]
    no_sign: bool,
}

#[derive(Args)]
pub struct Run {
    #[command(flatten)]
    project: Options,
    #[command(flatten)]
    destination: Destination,
}

#[derive(Args)]
struct Options {
    #[command(flatten)]
    location: Location,
    /// Use the Release configuration (default: Debug).
    #[arg(long)]
    release: bool,
    /// Override the minimum iOS version for the host app and Scoop framework.
    #[arg(long, env = "IPHONEOS_DEPLOYMENT_TARGET", value_name = "VERSION")]
    ios_deployment_target: Option<String>,
    /// Set Xcode's DerivedData directory. Defaults to Xcode's project setting.
    #[arg(long, value_name = "PATH")]
    derived_data: Option<PathBuf>,
}

#[derive(Args)]
#[group(required = true, multiple = false)]
struct Destination {
    /// Install and launch on this simulator, booting it if needed.
    #[arg(long, value_name = "UDID")]
    simulator: Option<String>,
    /// Install and launch on this paired iOS device using Xcode development signing.
    #[arg(long, value_name = "UDID")]
    device: Option<String>,
}

impl Sdk {
    fn platform(self) -> &'static str {
        match self {
            Self::Simulator => "iOS Simulator",
            Self::Device => "iOS",
        }
    }
}

impl Build {
    pub fn execute(self) -> Result<()> {
        let destination = format!("generic/platform={}", self.sdk.platform());
        let product = self.project.build(self.sdk, destination, self.no_sign)?;
        println!("{}", product.path().display());
        Ok(())
    }
}

impl Run {
    pub fn execute(self) -> Result<()> {
        let (sdk, id) = match &self.destination.simulator {
            Some(id) => (Sdk::Simulator, id),
            None => (
                Sdk::Device,
                self.destination
                    .device
                    .as_ref()
                    .context("select a device")?,
            ),
        };
        let destination = format!("platform={},id={id}", sdk.platform());
        let product = self.project.build(sdk, destination, false)?;
        let app = product.path();
        match sdk {
            Sdk::Simulator => {
                tools::run(Command::new("xcrun").args(["simctl", "bootstatus", id, "-b"]))?;
                tools::run(
                    Command::new("xcrun")
                        .args(["simctl", "install", id])
                        .arg(&app),
                )?;
                tools::run(Command::new("xcrun").args([
                    "simctl",
                    "launch",
                    "--terminate-running-process",
                    id,
                    &product.bundle_id,
                ]))
            }
            Sdk::Device => {
                tools::run(
                    Command::new("xcrun")
                        .args(["devicectl", "device", "install", "app", "--device", id])
                        .arg(&app),
                )?;
                tools::run(Command::new("xcrun").args([
                    "devicectl",
                    "device",
                    "process",
                    "launch",
                    "--device",
                    id,
                    "--terminate-existing",
                    &product.bundle_id,
                ]))
            }
        }
    }
}

impl Options {
    fn build(&self, sdk: Sdk, destination: String, no_sign: bool) -> Result<Product> {
        let project = self.location.generate()?;
        let configuration = if self.release { "Release" } else { "Debug" };
        let mut args: Vec<OsString> = vec!["-project".into(), project.into_os_string()];
        args.extend(
            [
                "-scheme",
                "App",
                "-configuration",
                configuration,
                "-destination",
                &destination,
            ]
            .map(Into::into),
        );
        if let Some(derived) = &self.derived_data {
            args.push("-derivedDataPath".into());
            args.push(std::path::absolute(derived)?.into_os_string());
        }
        if let Some(version) = &self.ios_deployment_target {
            args.push(format!("IPHONEOS_DEPLOYMENT_TARGET={version}").into());
        }
        if no_sign {
            args.push("CODE_SIGNING_ALLOWED=NO".into());
        } else if matches!(sdk, Sdk::Device) {
            args.push("-allowProvisioningUpdates".into());
        }
        tools::run(Command::new("xcodebuild").args(&args).arg("build"))?;
        let settings = Command::new("xcodebuild")
            .args(&args)
            .args(["-showBuildSettings", "-json"])
            .stderr(Stdio::inherit())
            .output()
            .context("read Xcode product settings")?;
        ensure!(
            settings.status.success(),
            "xcodebuild -showBuildSettings exited with {}",
            settings.status
        );
        product(&settings.stdout)
    }
}

#[derive(Deserialize)]
struct Settings {
    target: String,
    #[serde(rename = "buildSettings")]
    settings: serde_json::Value,
}

#[derive(Deserialize)]
struct Product {
    #[serde(rename = "TARGET_BUILD_DIR")]
    directory: PathBuf,
    #[serde(rename = "WRAPPER_NAME")]
    wrapper: String,
    #[serde(rename = "PRODUCT_BUNDLE_IDENTIFIER")]
    bundle_id: String,
}

impl Product {
    fn path(&self) -> PathBuf {
        self.directory.join(&self.wrapper)
    }
}

fn product(json: &[u8]) -> Result<Product> {
    let entries: Vec<Settings> =
        serde_json::from_slice(json).context("read Xcode build settings JSON")?;
    let app = entries
        .into_iter()
        .find(|s| s.target == "App")
        .context("Xcode returned no settings for the App target")?;
    serde_json::from_value(app.settings)
        .context("read application path and identifier from the App target")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_the_selected_app_settings_among_multiple_targets() {
        let result = product(br#"[
            {"target":"Build Scoop", "buildSettings":{}},
            {"target":"App", "buildSettings":{"TARGET_BUILD_DIR":"/Build Output","WRAPPER_NAME":"My Counter.app","PRODUCT_BUNDLE_IDENTIFIER":"org.test.counter"}}
        ]"#).unwrap();
        assert_eq!(result.path(), PathBuf::from("/Build Output/My Counter.app"));
        assert_eq!(result.bundle_id, "org.test.counter");
    }
}
