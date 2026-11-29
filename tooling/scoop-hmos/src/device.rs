use std::process::Command;

use anyhow::{Context, Result, ensure};
use clap::Args;

use crate::{build, tools};

#[derive(Args)]
pub struct Run {
    #[command(flatten)]
    build: build::Build,
    /// HDC target ID; optional when exactly one device is online.
    #[arg(long)]
    device: Option<String>,
}

fn choose_device(output: &str, requested: Option<&str>) -> Result<String> {
    let devices: Vec<_> = output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && *line != "[Empty]")
        .collect();
    if let Some(device) = requested {
        ensure!(
            devices.contains(&device),
            "HDC device {device:?} is not online; devices: {}",
            devices.join(", ")
        );
        return Ok(device.to_owned());
    }
    ensure!(
        devices.len() == 1,
        "expected one online HDC device; use --device to select from: {}",
        devices.join(", ")
    );
    Ok(devices[0].to_owned())
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn installed(output: &str) -> Result<()> {
    ensure!(
        output
            .to_ascii_lowercase()
            .contains("install bundle successfully"),
        "HDC installation failed:\n{output}"
    );
    Ok(())
}

impl Run {
    pub fn execute(self) -> Result<()> {
        let product = self.build.execute()?;
        let devices = tools::output(Command::new(&product.hdc).args(["list", "targets"]))?;
        let device = choose_device(&devices, self.device.as_deref())?;
        let result = tools::output(
            Command::new(&product.hdc)
                .args(["-t", &device, "install", "-r"])
                .arg(&product.hap),
        )?;
        installed(&result)?;
        print!("{result}");
        let result = tools::output(Command::new(&product.hdc).args([
            "-t",
            &device,
            "shell",
            &format!(
                "aa start -b {} -a {}",
                shell_quote(&product.bundle),
                shell_quote(&product.ability)
            ),
        ]))?;
        ensure!(
            result
                .to_ascii_lowercase()
                .contains("start ability successfully"),
            "HDC application launch failed:\n{result}"
        );
        println!(
            "Started {} on {} ({})",
            product.bundle,
            device,
            product.hap.to_str().context("HAP path must be UTF-8")?
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_selection_requires_an_unambiguous_online_target() {
        assert_eq!(
            choose_device("127.0.0.1:5555\n", None).unwrap(),
            "127.0.0.1:5555"
        );
        assert!(choose_device("[Empty]\n", None).is_err());
        assert!(choose_device("first\nsecond\n", None).is_err());
        assert_eq!(
            choose_device("first\nsecond\n", Some("second")).unwrap(),
            "second"
        );
        assert!(choose_device("first\n", Some("second")).is_err());
    }

    #[test]
    fn hdc_text_failure_is_not_a_successful_install() {
        assert!(
            installed("[Info]App install path:/tmp/app.hap\n[Fail]failed to install bundle\n")
                .is_err()
        );
        assert!(
            installed("[Info]App install path:/tmp/app.hap\n[Info]install bundle successfully.\n")
                .is_ok()
        );
        assert_eq!(shell_quote("App's Ability"), "'App'\\''s Ability'");
    }
}
