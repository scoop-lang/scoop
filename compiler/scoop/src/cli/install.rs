//! Install the host program produced by the normal release build.
use std::path::{Path, PathBuf};

use clap::{Args, CommandFactory};
use scoop::{BuildOutcome, BuildResult};
use scoop_manifest::{
    DependencyCoordinateKey as Key,
    package::{RegistryUrl, format::parse_coordinate},
};
use scoop_protocol::{
    CompilationPurpose,
    package::{InstallEntriesV1, PackageMemberSelectionV1},
};
use scoop_toolchain::host_executable_name;

use super::args::{BuildOptions, Cli, DRIVER_NAME};
use super::commands::config;
use super::presentation::Reporter;

mod store;

#[derive(Args)]
#[command(
    group(clap::ArgGroup::new("source").required(true).args(["package", "path", "list"])),
    after_help = "Builds one executable Cone in release mode for this host. By default the program goes in $SCOOP_HOME/bin (usually ~/.scoop/bin). In Cone.toml use [tool.install] to select bin, subcommand or generator entries."
)]
pub(super) struct InstallArgs {
    /// Select an exact version or the latest supported stable executable.
    #[arg(value_name = "GROUP:NAME[:VERSION]")]
    package: Option<String>,
    /// Build a manifest Cone from a local directory or Cone.toml.
    #[arg(long)]
    path: Option<PathBuf>,
    /// Install a specific executable member from --path.
    #[arg(
        short = 'p',
        long = "package",
        requires = "path",
        conflicts_with_all = ["package", "list"],
        value_name = "GROUP:NAME"
    )]
    member: Option<Key>,
    /// Registry URL or local. Defaults to the user's configured registry.
    #[arg(long, conflicts_with_all = ["path", "list"])]
    registry: Option<RegistryUrl>,
    /// Do not access the network.
    #[arg(long, conflicts_with = "list")]
    offline: bool,
    /// List installed user packages and their entry points.
    #[arg(long)]
    list: bool,
}

fn selection(args: &InstallArgs) -> BuildResult<PackageMemberSelectionV1> {
    if args.path.is_some() {
        return Ok(PackageMemberSelectionV1::InstallPath {
            member: args.member.clone(),
        });
    }
    let text = args
        .package
        .as_deref()
        .ok_or_else(|| config("expected group:name[:version] or --path"))?;
    let (key, version) = if text.split(':').count() == 3 {
        let coordinate = parse_coordinate(text).map_err(config)?;
        (
            Key::from_coordinate(&coordinate),
            Some(coordinate.version().to_owned()),
        )
    } else {
        (text.parse().map_err(config)?, None)
    };
    Ok(PackageMemberSelectionV1::Install {
        key,
        version,
        registry: args.registry.clone(),
    })
}

fn home() -> BuildResult<PathBuf> {
    scoop_toolchain::scoop_home()
        .ok_or_else(|| config("cannot locate installation directory, set SCOOP_HOME"))
}

pub(super) fn execute(
    args: InstallArgs,
    sysroot: Option<PathBuf>,
    package_manager: Option<PathBuf>,
    enable_gc_stress: bool,
    enable_startup_stats: bool,
    reporter: &Reporter,
) -> BuildResult<()> {
    let home = home()?;
    if args.list {
        return store::list(&home);
    }
    let selection = selection(&args)?;
    let options = BuildOptions {
        root_input: args.path,
        packages: scoop::options::PackageOptions {
            offline: args.offline,
            ..Default::default()
        },
        release: true,
        ..Default::default()
    };
    let plan = super::build::plan(
        options,
        sysroot,
        package_manager,
        None,
        CompilationPurpose::Production,
        true,
        enable_gc_stress,
        enable_startup_stats,
        reporter.diagnostics_policy(),
        Some(selection),
    )?;
    let [request] = <[_; 1]>::try_from(plan.requests)
        .map_err(|_| config("install requires exactly one executable Cone"))?;
    if request.graph.root_kind() != scoop_identity::RequestedConeKind::Executable {
        return Err(config("install requires an executable Cone"));
    }
    let entries = plan
        .install
        .ok_or_else(|| config("package manager did not supply installation entries"))?;
    check_names(&entries, request.graph.sysroot().as_path(), &home)?;
    let result = scoop::build(request)?;
    reporter.built(&result).map_err(config)?;
    let BuildOutcome::Executable {
        build, executable, ..
    } = result
    else {
        return Err(config("install did not produce an executable"));
    };
    let coordinate = build.graph.root().artifact().summary().cone().coordinate();
    store::install(&home, coordinate, entries, &executable)
}

fn check_names(entries: &InstallEntriesV1, sysroot: &Path, home: &Path) -> BuildResult<()> {
    store::paths(entries)?;
    if let Some(name) = &entries.subcommand {
        let command = sysroot
            .join("libexec/scoop/commands")
            .join(host_executable_name(format!("scoop-{name}")));
        if name == "help"
            || Cli::command().find_subcommand(name).is_some()
            || command.try_exists().map_err(config)?
        {
            return Err(config(format!(
                "Scoop subcommand '{name}' is provided by the toolchain"
            )));
        }
    }
    if let Some(name) = &entries.generator
        && scoop_toolchain::builtin_generator(name).is_some()
    {
        return Err(config(format!(
            "generator '{name}' is provided by the toolchain"
        )));
    }
    if let Some(name) = &entries.bin {
        let path =
            scoop_toolchain::installed_host_tool(name).map_err(super::commands::toolchain)?;
        // A manual toolchain may share the user bin directory. Ownership checks
        // there must allow upgrades of tools installed by the same package.
        let destination = home.join("bin").join(host_executable_name(name));
        if name == "scoop-install"
            || name == DRIVER_NAME
            || (path != destination && path.try_exists().map_err(config)?)
        {
            return Err(config(format!(
                "binary '{name}' is provided by the toolchain"
            )));
        }
    }
    Ok(())
}

pub(super) fn uninstall(package: Key) -> BuildResult<()> {
    store::uninstall(&home()?, &package)
}
