use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, bail, ensure};
use scoop_manifest::{RequestedConeKind, package::ToolMetadata};
use scoop_protocol::package::{PACKAGE_PROTOCOL_VERSION, PackageMembersV1};
use serde_json::Value;

use crate::{
    Args,
    config::{self, Config, Loaded},
    host_path,
    target::Target,
};

pub struct Input {
    pub settings: Loaded,
    pub executable: PathBuf,
    pub target: Target,
    pub profile: String,
    pub output_root: PathBuf,
    pub native_resources: Vec<PathBuf>,
}

pub fn prepare(args: &Args) -> Result<Input> {
    if let Some(executable) = &args.executable {
        let source = host_path::absolute(args.config.as_ref().context("--config is required")?)?;
        let settings = Loaded::finish(
            config::parse_external(&source)?,
            source.clone(),
            None,
            None,
            &BTreeMap::new(),
        )
        .with_context(|| source.display().to_string())?;
        let target = Target::parse(args.target.as_deref().context("--target is required")?)?;
        target.require_host()?;
        return Ok(Input {
            native_resources: Vec::new(),
            settings,
            executable: host_path::absolute(executable)?,
            target,
            profile: "prebuilt".into(),
            output_root: output_root(args, std::env::current_dir()?.join("target"))?,
        });
    }
    let own = std::env::current_exe()?;
    let installed_root = || {
        own.ancestors()
            .nth(4)
            .context("cannot locate bundle installation")
    };
    let sysroot = match args
        .sysroot
        .clone()
        .or_else(|| std::env::var_os("SCOOP_SYSROOT").map(PathBuf::from))
    {
        Some(path) => host_path::absolute(&path)?,
        None => installed_root()?.to_owned(),
    };
    let scoop = match args
        .scoop
        .clone()
        .or_else(|| std::env::var_os("SCOOP_DRIVER").map(PathBuf::from))
    {
        Some(path) => host_path::absolute(&path)?,
        None => installed_root()?
            .join("bin")
            .join(if cfg!(windows) { "sco.exe" } else { "scoop" }),
    };
    let base = || {
        let mut command = Command::new(&scoop);
        command.arg("--sysroot").arg(&sysroot);
        if let Some(pm) = &args.package_manager {
            command.arg("--package-manager").arg(pm);
        }
        command
    };
    let mut members = base();
    members.args(["pm", "--diagnostic-format", "human", "members", "--json"]);
    if let Some(root) = &args.root_input {
        members.arg(root);
    }
    if let Some(package) = &args.package {
        members.args(["-p", package]);
    }
    let result = members
        .output()
        .with_context(|| format!("execute {} pm members", scoop.display()))?;
    ensure!(
        result.status.success(),
        "Scoop member selection failed ({}): {}",
        result.status,
        String::from_utf8_lossy(&result.stderr)
    );
    let members: PackageMembersV1 =
        serde_json::from_slice(&result.stdout).context("invalid PM members JSON")?;
    ensure!(
        members.format == PACKAGE_PROTOCOL_VERSION,
        "scoop-bundle requires PM members protocol {PACKAGE_PROTOCOL_VERSION}, got {}; update the paired Scoop tools",
        members.format
    );
    let mut selected = members.members.iter().filter(|member| member.selected);
    let selection_error = "bundle requires exactly one selected Cone; use -p group:name";
    let member = selected.next().context(selection_error)?;
    ensure!(selected.next().is_none(), selection_error);
    ensure!(
        member.kind == RequestedConeKind::Executable,
        "bundle requires an executable Cone"
    );
    let coordinate = &member.coordinate;
    let manifest = member.manifest.to_path_buf()?;
    let (config, source) = match &args.config {
        Some(path) => {
            let path = host_path::absolute(path)?;
            (config::parse_external(&path)?, path)
        }
        None => member_config(&member.tool, &manifest)?,
    };
    let mut settings = Loaded::finish(
        config,
        source.clone(),
        Some(coordinate.name()),
        Some(coordinate.version()),
        &member.metadata,
    )
    .with_context(|| source.display().to_string())?;
    let profile = args.profile.unwrap_or_default().as_str();
    let target_dir = match &args.target_dir {
        Some(path) => host_path::absolute(path)?,
        None => members.root.to_path_buf()?.join("target"),
    };
    let mut build = base();
    build
        .arg("build")
        .arg(&manifest)
        .args(["--profile", profile, "--message-format", "json"])
        .arg("--target-dir")
        .arg(&target_dir);
    if let Some(version) = &args.macos_deployment_target {
        build.args(["--macos-deployment-target", version]);
        settings.config.macos.minimum_system_version = Some(version.clone());
    }
    if let Some(target) = &args.target {
        build.args(["--target", target]);
    }
    for (flag, enabled) in [
        ("--locked", args.locked),
        ("--offline", args.offline),
        ("--frozen", args.frozen),
    ] {
        if enabled {
            build.arg(flag);
        }
    }
    if let Some(jobs) = args.jobs {
        build.arg("-j").arg(jobs.to_string());
    }
    let output = build
        .output()
        .with_context(|| format!("execute {} build", scoop.display()))?;
    let mut success = None;
    for line in output
        .stderr
        .split(|&byte| byte == b'\n')
        .filter(|line| !line.is_empty())
    {
        if let Ok(record) = serde_json::from_slice::<Value>(line)
            && record["kind"] == "executable"
            && record["root"]["coordinate"]["group"] == coordinate.group()
            && record["root"]["coordinate"]["name"] == coordinate.name()
            && record["root"]["coordinate"]["version"] == coordinate.version()
        {
            success = Some(record);
        } else {
            eprintln!("{}", String::from_utf8_lossy(line));
        }
    }
    if !output.stdout.is_empty() {
        eprint!("{}", String::from_utf8_lossy(&output.stdout));
    }
    if !output.status.success() {
        bail!(
            "Scoop build failed ({}); no bundle was generated",
            output.status
        );
    }
    let success = success.context("Scoop build did not return the selected executable record")?;
    let target = Target::parse(
        success["target"]
            .as_str()
            .context("build JSON has no canonical target")?,
    )?;
    target.require_host()?;
    ensure!(
        success["profile"] == profile,
        "build profile does not match the request"
    );
    Ok(Input {
        native_resources: resources(&success)?,
        settings,
        executable: host_path::decode(&success["output"])?,
        target,
        profile: profile.into(),
        output_root: output_root(args, target_dir)?,
    })
}

fn member_config(
    tools: &BTreeMap<String, ToolMetadata>,
    manifest: &Path,
) -> Result<(Config, PathBuf)> {
    let entry = tools.get("bundle").with_context(|| {
        format!(
            "{}: missing [tool.bundle] configuration",
            manifest.display()
        )
    })?;
    let location = || format!("{}: [tool.bundle] at {:?}", manifest.display(), entry.span);
    let table: toml::Table = toml::from_str(&entry.toml).with_context(location)?;
    if let Some(reference) = table.get("config") {
        ensure!(
            table.len() == 1,
            "{}: tool.bundle.config cannot be combined with inline fields",
            manifest.display()
        );
        let relative = reference
            .as_str()
            .context("tool.bundle.config must be a path string")
            .with_context(location)?;
        let path = manifest
            .parent()
            .context("manifest has no directory")?
            .join(relative);
        return Ok((config::parse_external(&path)?, path));
    }
    Ok((
        table.try_into::<Config>().with_context(location)?,
        manifest.to_owned(),
    ))
}

fn resources(record: &Value) -> Result<Vec<PathBuf>> {
    let mut resources = std::collections::BTreeSet::new();
    for output in record["native_outputs"]
        .as_array()
        .context("build JSON has no native_outputs")?
    {
        for resource in output["resources"]
            .as_array()
            .context("native output has no resources")?
        {
            resources.insert(host_path::decode(resource)?);
        }
    }
    Ok(resources.into_iter().collect())
}

fn output_root(args: &Args, target: PathBuf) -> Result<PathBuf> {
    host_path::absolute(
        &args
            .output_dir
            .clone()
            .unwrap_or_else(|| args.target_dir.clone().unwrap_or(target).join("bundle")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn member_config_selects_only_bundle_and_resolves_its_external_file() {
        let root = tempfile::tempdir().unwrap();
        let manifest = root.path().join("Cone.toml");
        let external = root.path().join("Bundle.toml");
        let fields = "schema = 1\nidentifier = 'dev.example.app'\n";
        std::fs::write(&external, format!("[bundle]\n{fields}")).unwrap();
        let tools = |toml: &str| {
            BTreeMap::from([
                (
                    "bundle".into(),
                    ToolMetadata {
                        toml: toml.into(),
                        span: 20..26,
                    },
                ),
                (
                    "ios".into(),
                    ToolMetadata {
                        toml: "host-features = ['notification-response']".into(),
                        span: 50..53,
                    },
                ),
            ])
        };
        for (table, origin) in [(fields, &manifest), ("config = 'Bundle.toml'", &external)] {
            let (config, source) = member_config(&tools(table), &manifest).unwrap();
            assert_eq!(config.identifier, "dev.example.app");
            assert_eq!(&source, origin);
        }
    }
}
