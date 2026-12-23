use std::ffi::OsString;
use std::path::PathBuf;

use super::doc::DocArgs;
use clap::{Args, Parser, Subcommand};

mod forwarding;
pub(super) use forwarding::{option_width, with_single_file_arguments};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_external;
#[cfg(test)]
mod tests_forwarding;

pub(super) const DRIVER_NAME: &str = if cfg!(windows) { "sco" } else { "scoop" };

#[derive(Parser)]
#[command(
    name = DRIVER_NAME,
    version = scoop_toolchain::VERSION,
    about = "Build, check, format, test, run, and link Scoop programs",
    after_help = "Other commands run <SYSROOT>/libexec/scoop/commands/scoop-<command> or the corresponding user command in SCOOP_HOME/commands. Put Scoop options before an external command."
)]
pub(super) struct Cli {
    /// Scoop installation root; defaults to SCOOP_SYSROOT or the installation directory.
    #[arg(long, global = true)]
    pub sysroot: Option<PathBuf>,
    /// Explicit package manager; defaults to scoop-pm beside this executable.
    #[arg(long)]
    pub package_manager: Option<PathBuf>,
    /// Include runtime GC stress support, controlled by environment variables at run time.
    #[arg(long, global = true)]
    pub enable_gc_stress: bool,
    /// Include startup timing and metadata-count diagnostics in the linked runtime.
    #[arg(long, global = true)]
    pub enable_startup_stats: bool,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub(super) enum Command {
    /// Print shell registrations for Scoop, its companion tools and external commands.
    Completion {
        #[arg(value_enum)]
        shell: super::completion::Shell,
    },
    /// Run the separate Scoop package manager with all following arguments unchanged.
    Pm(super::package_manager::PmArgs),
    /// Install or list user executables, Scoop subcommands and generators.
    Install(super::install::InstallArgs),
    /// Remove all user tool entries installed by one Cone.
    Uninstall {
        #[arg(value_name = "GROUP:NAME")]
        package: scoop_manifest::DependencyCoordinateKey,
    },
    /// Create a new Cone from an executable, library or dynamic-library template.
    New(super::new::NewArgs),
    /// Build a library, dynamic-library, executable, or native-app from a Cone or one source file.
    Build(BuildArgs),
    /// Remove the entire target directory, including all profiles and build caches.
    Clean(super::clean::CleanArgs),
    /// Check a Cone or source file without producing a root artifact.
    Check(super::check::CheckArgs),
    /// Format source files, or check their formatting without writing.
    Fmt(super::format::FormatArgs),
    /// Build and run a program. Wasm GC uses Node.js from PATH.
    #[command(
        after_help = "For a .scoop file, the first program positional argument starts forwarding. Use -- before a first program option, such as --help. All later arguments are forwarded unchanged."
    )]
    Run(RunArgs),
    /// Run a Cone’s tests. Wasm GC uses Node.js from PATH.
    Test(TestArgs),
    /// Link existing artifacts without compiling sources.
    Link(LinkArgs),
    /// Generate an offline API documentation site from manifest Cones.
    Doc(DocArgs),
    #[command(external_subcommand)]
    External(Vec<OsString>),
}

pub(super) use scoop::options::{BuildOptions, DumpScope, Emit, MessageFormat, NativeOptions};

#[derive(Args)]
pub(super) struct BuildArgs {
    #[command(flatten)]
    pub options: BuildOptions,
    /// Emit build results on stdout while keeping human progress and diagnostics on stderr.
    #[arg(long, hide = true, conflicts_with = "message_format")]
    pub result_json: bool,
    #[arg(short = 'o')]
    pub output: Option<PathBuf>,
    /// Publish the root .slib without preparing runtime or linking an executable.
    #[arg(long)]
    pub emit_slib: bool,
    /// Compile the root test artifact; requires --emit-slib.
    #[arg(long, requires = "emit_slib")]
    pub tests: bool,
    /// Save compiler observations, including generated source, to --dump-dir.
    #[arg(long, requires = "dump_dir")]
    pub emit: Option<Emit>,
    /// Observation output directory, grouped by Cone identity.
    #[arg(long, requires = "emit")]
    pub dump_dir: Option<PathBuf>,
    /// Observe the root Cone or all source Cones.
    #[arg(long, requires = "emit")]
    pub dump_scope: Option<DumpScope>,
}

#[derive(Args)]
pub(super) struct RunArgs {
    #[command(flatten)]
    pub options: BuildOptions,
    #[arg(last = true, allow_hyphen_values = true)]
    pub program_args: Vec<OsString>,
}

#[derive(Args)]
pub(super) struct TestArgs {
    #[command(flatten)]
    pub options: BuildOptions,
    /// Build and link without running the test executable.
    #[arg(long, conflicts_with = "list")]
    pub no_run: bool,
    /// List matching tests, including ignored cases and their reasons.
    #[arg(long)]
    pub list: bool,
    /// Match a substring of the complete test name, including its container.
    #[arg(long)]
    pub filter: Option<String>,
    /// Select only tests marked Ignore.
    #[arg(long)]
    pub ignored: bool,
    /// Show test stdout/stderr as it is produced instead of capturing it.
    #[arg(long, conflicts_with_all = ["list", "no_run"])]
    pub nocapture: bool,
}

#[derive(Args)]
pub(super) struct LinkArgs {
    #[arg(long)]
    pub cache_dir: Option<PathBuf>,
    #[arg(long)]
    pub root_slib: PathBuf,
    #[arg(long)]
    pub dependency_slib: Vec<PathBuf>,
    #[arg(long)]
    pub cone_path: Vec<PathBuf>,
    /// Link for a native target, wasm32-wasip1, wasm32-wasip2, wasm32-wasip3 or wasm32-unknown-wasmgc. All input artifacts must match.
    #[arg(long)]
    pub target: Option<String>,
    #[command(flatten)]
    pub native: NativeOptions,
    #[arg(long)]
    pub runtime_objects: Option<PathBuf>,
    #[arg(long)]
    pub library_path: Vec<PathBuf>,
    #[arg(short = 'o')]
    pub output: PathBuf,
    #[arg(long)]
    pub dump_plan: bool,
    #[arg(long, default_value = "human")]
    pub message_format: MessageFormat,
}

impl Command {
    pub fn message_format(&self) -> MessageFormat {
        match self {
            Self::New(_)
            | Self::Completion { .. }
            | Self::External(_)
            | Self::Pm(_)
            | Self::Install(_)
            | Self::Uninstall { .. } => MessageFormat::Human,
            Self::Build(args) => args.options.message_format,
            Self::Run(args) => args.options.message_format,
            Self::Test(args) => args.options.message_format,
            Self::Link(args) => args.message_format,
            Self::Doc(args) => args.message_format,
            Self::Check(args) => args.message_format,
            Self::Clean(args) => args.message_format,
            Self::Fmt(args) => args.message_format,
        }
    }
}
