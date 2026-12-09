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
        RegistryCommand::Add { root, archive } => {
            let coordinate = registry::add(&root, &archive)?;
            print_line(format_args!("Added {coordinate}"))
        }
        RegistryCommand::Check { root, against } => registry::check(&root, &against),
        RegistryCommand::Yank(args) => registry::yank(&args.root, &args.coordinate, true),
        RegistryCommand::Unyank(args) => registry::yank(&args.root, &args.coordinate, false),
    }
}
