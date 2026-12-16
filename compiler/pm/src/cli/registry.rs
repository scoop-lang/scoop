use super::*;
use scoop_pm::publish::registry;

#[derive(Args)]
pub(super) struct RegistryArgs {
    #[command(subcommand)]
    command: RegistryCommand,
}

#[derive(Subcommand)]
enum RegistryCommand {
    /// Initialize a static registry directory.
    Init {
        #[arg(long)]
        root: PathBuf,
    },
    /// Rebuild packages.json and backfill missing version details from source archives.
    Reindex {
        #[arg(long)]
        root: PathBuf,
    },
    /// Import a source archive and its adjacent target archives.
    Add {
        #[arg(long)]
        root: PathBuf,
        archive: PathBuf,
    },
    /// Compare candidate indexes and new archives to an accepted directory.
    Check {
        #[arg(long)]
        root: PathBuf,
        #[arg(long)]
        against: PathBuf,
        /// Build newly added packages that support this target.
        #[arg(long)]
        build_target: Option<String>,
        #[arg(long, requires = "build_target")]
        sysroot: Option<PathBuf>,
        #[arg(long, requires = "build_target")]
        scoopc: Option<PathBuf>,
        #[arg(long, requires = "build_target")]
        package_cache_dir: Option<PathBuf>,
    },
    /// Exclude a published version from new selections.
    Yank(VersionArgs),
    /// Restore a withdrawn version to new selections.
    Unyank(VersionArgs),
}

#[derive(Args)]
struct VersionArgs {
    #[arg(long)]
    root: PathBuf,
    #[arg(value_parser = scoop_manifest::package::format::parse_coordinate)]
    coordinate: scoop_identity::ConeCoordinate,
}

pub(super) fn execute(args: RegistryArgs) -> PmResult<()> {
    match args.command {
        RegistryCommand::Init { root } => registry::init(&root),
        RegistryCommand::Reindex { root } => registry::reindex(&root),
        RegistryCommand::Add { root, archive } => {
            let coordinate = registry::add(&root, &archive)?;
            print_line(format_args!("Added {coordinate}"))
        }
        RegistryCommand::Check {
            root,
            against,
            build_target,
            sysroot,
            scoopc,
            package_cache_dir,
        } => {
            let Some(target) = build_target else {
                return registry::check(&root, &against);
            };
            let target = scoop_toolchain::select_target(&target)
                .map_err(|e| PmError::new(e.code(), e.to_string()))?;
            let target = target.target().contract().canonical_triple();
            let cwd = std::env::current_dir().map_err(|e| PmError::io(&root, e))?;
            let cache = scoop_pm::cache::PackageCache::resolve(&cwd, package_cache_dir.as_deref())?;
            registry::check_target(&root, &against, Some(target), |coordinate, cone| {
                super::package::build(
                    coordinate,
                    cone,
                    target,
                    sysroot.as_deref(),
                    scoopc.as_deref(),
                    &cache,
                    false,
                )
            })
        }
        RegistryCommand::Yank(args) => registry::yank(&args.root, &args.coordinate, true),
        RegistryCommand::Unyank(args) => registry::yank(&args.root, &args.coordinate, false),
    }
}
