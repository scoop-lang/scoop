use std::{io::Write, path::PathBuf};

use clap::{Args, Parser, Subcommand, ValueEnum};
use scoop_manifest::DependencyCoordinateKey;
use scoop_pm::{MemberSelection, PmError, PmResult, Workspace};
use scoop_protocol::HostPathCarrier;
use scoop_protocol::package::{PACKAGE_PROTOCOL_VERSION, PackageMemberV1, PackageMembersV1};

mod deps;
mod discovery;
mod edit;
mod metadata;
mod package;
mod registry;
mod resolve;

// Compare relative CLI inputs with the canonical workspace member paths.
// On Windows the process can inherit an 8.3 spelling of its directory.
fn workspace_cwd() -> PmResult<PathBuf> {
    let cwd = std::path::Path::new(".");
    dunce::canonicalize(cwd).map_err(|error| PmError::io(cwd, error))
}

#[derive(Parser)]
#[command(name = "scoop-pm", version = scoop_toolchain::VERSION, about = "Manage Scoop workspaces and packages")]
struct Cli {
    /// Select the stderr diagnostic format independently of command data output.
    #[arg(long, global = true, value_enum)]
    diagnostic_format: Option<DiagnosticFormat>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Clone, Copy, ValueEnum)]
enum DiagnosticFormat {
    Human,
    Json,
}

#[derive(Subcommand)]
enum Command {
    /// Create an empty virtual workspace.
    New {
        #[arg(long, value_name = "DIRECTORY")]
        workspace: PathBuf,
    },
    /// List local members and expanded source selections without resolving dependencies.
    Members(LocalMembersArgs),
    /// Search a static registry locally, or list available packages without keywords.
    Search(discovery::Search),
    /// Show a registry package, available versions and the selected version's details.
    Info(discovery::Info),
    /// Add or replace one dependency declaration without resolving or fetching.
    Add(edit::AddArgs),
    /// Remove one dependency declaration without updating Cone.lock.
    Remove(edit::EditArgs),
    /// Read exact dependency graphs from Cone.lock without fetching or updating.
    Deps(deps::DepsArgs),
    /// List locked compilation purposes for a target as versioned JSON.
    LockedPurposes(deps::LockedPurposesArgs),
    /// Return the locked local project model as versioned JSON without updating Cone.lock.
    Metadata(metadata::MetadataArgs),
    /// Resolve selected dependency graphs and prepare their source packages.
    Resolve(resolve::ResolveArgs),
    /// Fetch the exact source packages from existing selected lock records.
    Fetch(resolve::ResolveArgs),
    /// Update compatible registry versions or Git references.
    Update(resolve::UpdateArgs),
    /// Prepare local inputs using one JSON request on stdin and response on stdout.
    Prepare,
    /// Maintain a local static HTTP registry directory.
    Registry(registry::RegistryArgs),
    /// Create source and per-target static archives for publication.
    Package(package::PackageArgs),
    /// Package selected Cones and publish their versions to the local registry.
    Publish(package::PublishArgs),
    /// Bind installed library sources to dependencies already resolved by the application.
    #[command(hide = true)]
    BindLibrary {
        directory: PathBuf,
        #[arg(long, value_parser = scoop_manifest::package::format::parse_coordinate)]
        coordinate: scoop_identity::ConeCoordinate,
        #[arg(long)]
        target: String,
        #[arg(long, value_parser = scoop_manifest::package::format::parse_coordinate)]
        dependency: Vec<scoop_identity::ConeCoordinate>,
    },
}

#[derive(Args)]
struct MembersArgs {
    #[command(flatten)]
    subprojects: scoop_toolchain::SubprojectArgs,
    /// Workspace/Cone directory or Cone.toml; otherwise discover from the current directory.
    input: Option<PathBuf>,
    #[arg(long, conflicts_with = "package")]
    workspace: bool,
    #[arg(short = 'p', long = "package", value_name = "GROUP:NAME")]
    package: Vec<DependencyCoordinateKey>,
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
struct LocalMembersArgs {
    #[command(flatten)]
    members: MembersArgs,
    /// Read unsaved local Cone.toml texts as versioned JSON from stdin.
    #[arg(long)]
    overlays_stdin: bool,
}

fn workspace_values(selection: scoop_toolchain::completion::Selection) -> Option<Vec<String>> {
    let cwd = workspace_cwd().ok()?;
    let workspace = Workspace::discover(&cwd, selection.input.as_deref()).ok()?;
    let Some(role) = selection.role else {
        return Some(
            workspace
                .members
                .keys()
                .filter(|key| !selection.packages.contains(key))
                .map(ToString::to_string)
                .collect(),
        );
    };
    let selected = if selection.workspace {
        MemberSelection::All
    } else if selection.packages.is_empty() {
        MemberSelection::Default
    } else {
        MemberSelection::Packages(selection.packages)
    };
    Some(
        workspace
            .select(&selected)
            .ok()?
            .into_iter()
            .flat_map(|member| &member.document.subprojects)
            .filter(|project| project.role == role)
            .map(|project| project.name.clone())
            .collect(),
    )
}

pub fn run() -> Result<(), (PmError, bool)> {
    scoop_toolchain::completion::serve_with(|request| {
        request.complete_with_workspace(
            <Cli as clap::CommandFactory>::command(),
            &request.before,
            |_, selection| workspace_values(selection).unwrap_or_default(),
        )
    });
    let cli = Cli::parse();
    let machine = match cli.diagnostic_format {
        Some(DiagnosticFormat::Human) => false,
        Some(DiagnosticFormat::Json) => true,
        None => {
            matches!(&cli.command, Command::Prepare | Command::LockedPurposes(_))
                || matches!(&cli.command, Command::Members(args) if args.members.json)
                || matches!(&cli.command, Command::Metadata(args) if args.json())
        }
    };
    scoop_process::initialize().map_err(|error| {
        (
            PmError::new(scoop_source::DiagnosticCode::E2204, error.to_string()),
            machine,
        )
    })?;
    let result = execute(cli, machine);
    scoop_process::finish_interruption();
    result.map_err(|error| (error, machine))
}

fn print_line(line: std::fmt::Arguments<'_>) -> PmResult<()> {
    writeln!(std::io::stdout().lock(), "{line}").map_err(|error| {
        PmError::new(
            scoop_source::DiagnosticCode::E2204,
            format!("cannot write package manager output: {error}"),
        )
    })
}

fn execute(cli: Cli, machine: bool) -> PmResult<()> {
    match cli.command {
        Command::New { workspace } => create_workspace(&workspace),
        Command::Members(args) => members(args),
        Command::Add(args) => edit::add(args),
        Command::Search(args) => discovery::search(args),
        Command::Info(args) => discovery::info(args),
        Command::Remove(args) => edit::remove(args),
        Command::Deps(args) => deps::execute(args),
        Command::LockedPurposes(args) => deps::locked_purposes(args),
        Command::Metadata(args) => metadata::execute(args),
        Command::Resolve(args) => resolve::execute(args, false, None, None, machine),
        Command::Fetch(args) => resolve::execute(args, true, None, None, machine),
        Command::Update(args) => resolve::update(args, machine),
        Command::Prepare => prepare(),
        Command::Registry(args) => registry::execute(args),
        Command::Package(args) => package::execute(args),
        Command::Publish(args) => package::publish(args),
        Command::BindLibrary {
            directory,
            coordinate,
            target,
            dependency,
        } => {
            let source =
                scoop_pm::prepare::bind_library(&directory, &coordinate, &target, &dependency)?;
            let json = serde_json::to_string(&source).map_err(|error| {
                PmError::new(scoop_source::DiagnosticCode::ICE2501, error.to_string())
            })?;
            print_line(format_args!("{json}"))
        }
    }
}

fn prepare() -> PmResult<()> {
    let request = serde_json::from_reader(std::io::stdin().lock()).map_err(|error| {
        PmError::new(
            scoop_source::DiagnosticCode::E2502,
            format!("invalid package preparation request: {error}"),
        )
    })?;
    let prepared =
        scoop_pm::prepare::prepare(request, scoop_pm::progress::Progress::for_prepare())?;
    let response = serde_json::to_vec(&prepared)
        .map_err(|error| PmError::new(scoop_source::DiagnosticCode::ICE2501, error.to_string()))?;
    let mut stdout = std::io::stdout().lock();
    stdout
        .write_all(&response)
        .and_then(|()| stdout.flush())
        .map_err(|error| {
            PmError::new(
                scoop_source::DiagnosticCode::E2201,
                format!("cannot write package preparation response: {error}"),
            )
        })
}

fn create_workspace(directory: &std::path::Path) -> PmResult<()> {
    let cwd = std::env::current_dir()
        .map_err(|error| PmError::new(scoop_source::DiagnosticCode::E2201, error.to_string()))?;
    let directory = cwd.join(directory);
    if directory
        .try_exists()
        .map_err(|error| PmError::new(scoop_source::DiagnosticCode::E2201, error.to_string()))?
    {
        return Err(PmError::new(
            scoop_source::DiagnosticCode::E2020,
            format!("refusing to overwrite {}", directory.display()),
        ));
    }
    if let Some(parent) = directory.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            PmError::new(scoop_source::DiagnosticCode::E2201, error.to_string())
        })?;
    }
    std::fs::create_dir(&directory)
        .map_err(|error| PmError::new(scoop_source::DiagnosticCode::E2201, error.to_string()))?;
    let manifest = directory.join("Cone.toml");
    std::fs::write(&manifest, "schema = 1\n\n[workspace]\nmembers = []\n").map_err(|error| {
        PmError::new(
            scoop_source::DiagnosticCode::E2201,
            format!("{}: {error}", manifest.display()),
        )
    })?;
    print_line(format_args!("Created workspace {}", directory.display()))
}

fn members(args: LocalMembersArgs) -> PmResult<()> {
    let cwd = std::env::current_dir()
        .map_err(|error| PmError::new(scoop_source::DiagnosticCode::E2201, error.to_string()))?;
    let overlays = metadata::read_overlays(args.overlays_stdin)?;
    let args = args.members;
    let mut workspace = Workspace::discover_with_overlays(&cwd, args.input.as_deref(), overlays)?;
    let selection = if args.workspace {
        MemberSelection::All
    } else if args.package.is_empty() {
        MemberSelection::Default
    } else {
        MemberSelection::Packages(args.package)
    };
    let selected = workspace.select_roots(
        &selection,
        args.subprojects.selection().as_ref(),
        None,
        None,
    )?;
    if args.json {
        let host_path = |path: &std::path::Path| {
            HostPathCarrier::from_path(path).map_err(|error| {
                PmError::new(scoop_source::DiagnosticCode::ICE2501, error.to_string())
            })
        };
        let members = workspace
            .members
            .values()
            .map(|member| {
                Ok(PackageMemberV1 {
                    coordinate: member.cone.coordinate.clone(),
                    kind: member.cone.kind,
                    path: member.relative_path.clone(),
                    directory: host_path(&member.directory)?,
                    manifest: host_path(&member.manifest)?,
                    selected: selected.contains(&DependencyCoordinateKey::from_coordinate(
                        &member.cone.coordinate,
                    )),
                    owner: member.owner.clone(),
                    subprojects: member.document.subprojects.clone(),
                    sources: member.cone.sources.clone(),
                    test_sources: member.cone.test_sources.clone(),
                    metadata: member.cone.metadata.clone(),
                    tool: member.document.tool.clone(),
                })
            })
            .collect::<PmResult<Vec<_>>>()?;
        let result = PackageMembersV1 {
            format: PACKAGE_PROTOCOL_VERSION,
            root: host_path(&workspace.root)?,
            members,
        };
        print_line(format_args!(
            "{}",
            serde_json::to_string_pretty(&result).map_err(|error| PmError::new(
                scoop_source::DiagnosticCode::ICE2501,
                error.to_string()
            ))?
        ))?;
    } else {
        for member in workspace.members.values() {
            print_line(format_args!(
                "{} {} ({})",
                if selected.contains(&DependencyCoordinateKey::from_coordinate(
                    &member.cone.coordinate
                )) {
                    "*"
                } else {
                    " "
                },
                member.cone.coordinate,
                member.relative_path
            ))?;
        }
    }
    Ok(())
}
