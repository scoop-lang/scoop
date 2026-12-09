use super::*;
use scoop_pm::{cache::PackageCache, lockfile::Lockfile, publish::package::PackagePlan};
use scoop_process::CommandExt;
use std::{path::Path, process::Command};

#[derive(Args)]
pub(super) struct PackageArgs {
    input: Option<PathBuf>,
    #[arg(short = 'p', long = "package", value_name = "GROUP:NAME")]
    members: Vec<DependencyCoordinateKey>,
    #[arg(long, conflicts_with = "members")]
    workspace: bool,
    #[arg(long, conflicts_with = "check")]
    list: bool,
    #[arg(long)]
    check: bool,
    #[arg(long, requires = "check")]
    target: Option<String>,
    #[arg(long)]
    target_dir: Option<PathBuf>,
    #[arg(long)]
    sysroot: Option<PathBuf>,
    #[arg(long)]
    package_cache_dir: Option<PathBuf>,
    #[arg(long)]
    offline: bool,
    /// Compiler passed to the paired build driver during --check.
    #[arg(long, requires = "check")]
    scoopc: Option<PathBuf>,
}

pub(super) fn execute(args: PackageArgs) -> PmResult<()> {
    let cwd = std::env::current_dir().map_err(|e| PmError::io(Path::new("."), e))?;
    let workspace = Workspace::discover(&cwd, args.input.as_deref())?;
    let cache = PackageCache::resolve(&cwd, args.package_cache_dir.as_deref())?;
    let lock = Lockfile::read(&workspace.root.join("Cone.lock"))?;
    let output = args
        .target_dir
        .as_ref()
        .map(|p| cwd.join(p))
        .unwrap_or_else(|| workspace.root.join("target"))
        .join("package");
    let selection = if args.workspace {
        MemberSelection::All
    } else if args.members.is_empty() {
        MemberSelection::Default
    } else {
        MemberSelection::Packages(args.members.clone())
    };
    let selected = workspace.select(&selection)?;
    if selected.is_empty() {
        return Err(PmError::new(
            scoop_source::DiagnosticCode::E2018,
            "no workspace members selected",
        ));
    }
    for member in selected {
        let plan = PackagePlan::new(member, &cache, lock.as_ref(), &output, args.offline)?;
        if args.list {
            plan.list(std::io::stdout().lock())?;
            continue;
        }
        let archive = plan.write(&output, &cache, |source| {
            if args.check {
                check(&plan, source, &args, &cwd, &cache)
            } else {
                Ok(())
            }
        })?;
        print_line(format_args!(
            "Packaged {} at {}",
            plan.coordinate,
            archive.display()
        ))?;
    }
    Ok(())
}

fn check(
    plan: &PackagePlan,
    source: &Path,
    args: &PackageArgs,
    cwd: &Path,
    cache: &PackageCache,
) -> PmResult<()> {
    let triple = match args.target.as_deref() {
        Some(t) => t,
        None => scoop_toolchain::host_target_triple()
            .map_err(|e| PmError::new(e.code(), e.to_string()))?,
    };
    let target = scoop_toolchain::select_target(triple)
        .map_err(|e| PmError::new(e.code(), e.to_string()))?;
    let triple = target.target().contract().canonical_triple();
    let temporary = tempfile::tempdir().map_err(|e| PmError::io(cwd, e))?;
    let cone = temporary.path().join("cone");
    plan.unpack_check(source, triple, &cone)?;
    build(
        &plan.coordinate,
        &cone,
        triple,
        args.sysroot.as_deref(),
        args.scoopc.as_deref(),
        cache,
        args.offline,
    )
}

pub(super) fn build(
    coordinate: &scoop_identity::ConeCoordinate,
    cone: &Path,
    triple: &str,
    sysroot: Option<&Path>,
    compiler: Option<&Path>,
    cache: &PackageCache,
    offline: bool,
) -> PmResult<()> {
    let cwd = std::env::current_dir().map_err(|e| PmError::io(cone, e))?;
    let sysroot = cwd.join(
        scoop_toolchain::configured_sysroot_root(sysroot.map(Path::to_owned))
            .map_err(|e| PmError::new(e.code(), e.to_string()))?,
    );
    let manager = std::env::current_exe().map_err(|e| PmError::io(&cwd, e))?;
    let development_driver = manager.with_file_name(scoop_toolchain::host_executable_name("scoop"));
    let driver = if cfg!(windows) {
        let installed = manager.with_file_name("sco.exe");
        if installed
            .try_exists()
            .map_err(|e| PmError::io(&installed, e))?
        {
            installed
        } else {
            development_driver
        }
    } else {
        development_driver
    };
    let mut resolve = Command::new(&manager);
    resolve.arg("resolve");
    let mut build = Command::new(driver);
    build
        .arg("--package-manager")
        .arg(&manager)
        .args(["build", "--release", "--locked"]);
    if let Some(compiler) = compiler {
        build.arg("--scoopc").arg(cwd.join(compiler));
    }
    resolve.arg("--package-cache-dir").arg(cache.root());
    build.arg("--package-cache").arg(cache.root());
    for mut command in [resolve, build] {
        command
            .current_dir(cone)
            .arg("--target")
            .arg(triple)
            .arg("--sysroot")
            .arg(&sysroot);
        if offline {
            command.arg("--offline");
        }
        let status = command
            .scoop_spawn()
            .and_then(|mut child| child.wait())
            .map_err(|e| PmError::io(Path::new(command.get_program()), e))?;
        if !status.success() {
            return Err(PmError::new(
                scoop_source::DiagnosticCode::E2121,
                format!("checking {} for {triple} failed with {status}", coordinate),
            ));
        }
    }
    Ok(())
}
