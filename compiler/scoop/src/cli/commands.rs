use std::path::{Path, PathBuf};
use std::process::ExitStatus;

use scoop::{BuildDumpRequest, BuildFailure, BuildFailurePhase, BuildOutcome, BuildResult};

use super::args::*;
use super::presentation::Reporter;

pub(super) enum CommandOutcome {
    Complete(bool),
    Child(ExitStatus),
}

pub(super) fn execute(
    command: Command,
    sysroot: Option<PathBuf>,
    package_manager: Option<PathBuf>,
    enable_gc_stress: bool,
    enable_startup_stats: bool,
    reporter: &Reporter,
) -> BuildResult<CommandOutcome> {
    match command {
        Command::Completion { shell } => {
            super::completion::register(shell).map_err(config)?;
            Ok(CommandOutcome::Complete(true))
        }
        Command::Pm(args) => {
            super::package_manager::execute(args, package_manager).map(CommandOutcome::Child)
        }
        Command::Install(args) => {
            super::install::execute(
                args,
                sysroot,
                package_manager,
                enable_gc_stress,
                enable_startup_stats,
                reporter,
            )?;
            Ok(CommandOutcome::Complete(true))
        }
        Command::Uninstall { package } => {
            super::install::uninstall(package)?;
            Ok(CommandOutcome::Complete(true))
        }
        Command::External(args) => {
            super::external::execute(&args, sysroot).map(CommandOutcome::Child)
        }
        Command::Fmt(args) => {
            super::format::execute(args, package_manager, reporter).map(CommandOutcome::Complete)
        }
        Command::Clean(args) => {
            super::clean::execute(args, package_manager, reporter)?;
            Ok(CommandOutcome::Complete(true))
        }
        Command::New(args) => {
            super::new::execute(args)?;
            Ok(CommandOutcome::Complete(true))
        }
        Command::Doc(args) => {
            super::doc::execute(args, sysroot, package_manager, reporter)?;
            Ok(CommandOutcome::Complete(true))
        }
        Command::Check(args) => {
            super::check::execute(args, sysroot, package_manager, reporter)?;
            Ok(CommandOutcome::Complete(true))
        }
        Command::Build(args) => {
            let mut requests = super::build::plan(
                args.options,
                sysroot,
                package_manager,
                args.output,
                if args.tests {
                    scoop_protocol::CompilationPurpose::Test
                } else {
                    scoop_protocol::CompilationPurpose::Production
                },
                false,
                enable_gc_stress,
                enable_startup_stats,
                reporter.diagnostics_policy(),
                None,
            )?
            .requests;
            for request in &mut requests {
                request.emit_slib = args.emit_slib;
                if let (Some(emit), Some(directory)) = (args.emit, args.dump_dir.as_ref()) {
                    request.dumps = Some(BuildDumpRequest {
                        stages: emit.stages(),
                        directory: absolute(&request.cwd, directory.clone())?,
                        scope: match args.dump_scope.unwrap_or_default() {
                            DumpScope::Root => scoop::DumpScope::Root,
                            DumpScope::Sources => scoop::DumpScope::Sources,
                        },
                    });
                }
            }
            for result in scoop::build_all(requests)? {
                reporter.built(&result).map_err(config)?;
                if args.result_json {
                    Reporter::write_build_record(&result, std::io::stdout().lock())
                        .map_err(config)?;
                }
            }
            Ok(CommandOutcome::Complete(true))
        }
        Command::Run(args) => {
            let mut requests = super::build::plan(
                args.options,
                sysroot,
                package_manager,
                None,
                scoop_protocol::CompilationPurpose::Production,
                true,
                enable_gc_stress,
                enable_startup_stats,
                reporter.diagnostics_policy(),
                None,
            )?
            .requests;
            if requests.len() > 1 {
                requests.retain(|request| {
                    request.graph.root_kind() == scoop_identity::RequestedConeKind::Executable
                });
            }
            if requests.len() != 1 {
                return Err(
                    config("run requires exactly one selected executable".to_owned())
                        .with_help(scoop_source::DiagnosticCode::H2001, "use -p group:name"),
                );
            }
            let request = requests.pop().expect("one selected root");
            let triple = request.graph.target_selection().canonical_triple();
            let cwd = request.cwd.clone();
            let result = scoop::build(request)?;
            reporter.built(&result).map_err(config)?;
            match result {
                BuildOutcome::Executable {
                    build, executable, ..
                } => {
                    let status = super::run::program(
                        &executable,
                        &build.output,
                        &args.program_args,
                        &cwd,
                        triple,
                    )?;
                    // Some Unix launchers report an incompatible executable via the child status.
                    if !status.success()
                        && matches!(reporter.0, MessageFormat::Human)
                        && scoop_toolchain::host_target_triple().ok() != Some(triple)
                    {
                        eprintln!("{}", scoop_toolchain::execution_error(triple, status));
                    }
                    Ok(CommandOutcome::Child(status))
                }
                _ => Err(config("run did not produce an executable")),
            }
        }
        Command::Test(args) => {
            let requests = super::build::plan(
                args.options,
                sysroot,
                package_manager,
                None,
                scoop_protocol::CompilationPurpose::Test,
                !args.no_run && !args.list,
                enable_gc_stress,
                enable_startup_stats,
                reporter.diagnostics_policy(),
                None,
            )?
            .requests;
            let cwd = std::env::current_dir().map_err(config)?;
            let isolate: Vec<_> = requests
                .iter()
                .map(|request| request.graph.isolate_tests())
                .collect();
            for (result, isolate) in scoop::build_all(requests)?.into_iter().zip(isolate) {
                reporter.built(&result).map_err(config)?;
                if args.no_run {
                    continue;
                }
                let summary = result.artifacts().graph.root().artifact().summary();
                let directory = summary
                    .test_directory()
                    .ok_or_else(|| config("test artifact has no test directory"))?;
                use super::test_selection::{Purpose, select};
                let target = summary.cone().coordinate().name();
                let purpose = if args.list {
                    Purpose::List
                } else {
                    Purpose::Run
                };
                let selected = select(directory, args.filter.as_deref(), args.ignored, purpose);
                if args.list {
                    reporter.test_list(target, &selected).map_err(config)?;
                    continue;
                }
                let BuildOutcome::Executable {
                    build, executable, ..
                } = &result
                else {
                    return Err(config("test did not produce an executable"));
                };
                let status = super::test_run::program(
                    executable,
                    &build.output,
                    &selected,
                    super::test_run::Options {
                        isolate,
                        nocapture: args.nocapture,
                        triple: summary.target_selection().canonical_triple(),
                    },
                    &cwd,
                    reporter,
                    target,
                )?;
                if let Some(status) = status
                    && !status.success()
                {
                    return Ok(CommandOutcome::Child(status));
                }
            }
            Ok(CommandOutcome::Complete(true))
        }
        Command::Link(args) => {
            let cwd = std::env::current_dir().map_err(config)?;
            let sysroot = absolute(
                &cwd,
                scoop_toolchain::configured_sysroot_root(sysroot)
                    .map_err(crate::cli::commands::toolchain)?,
            )?;
            let (c_toolchain, final_link) = args.native.resolve(&cwd, &sysroot)?;
            let request = scoop::LinkRequest {
                cache_dir: absolute(
                    &cwd,
                    scoop_toolchain::configured_cache_root(
                        args.cache_dir,
                        c_toolchain.native_sysroot.as_deref(),
                    )
                    .map_err(crate::cli::commands::toolchain)?,
                )?,
                root_slib: absolute(&cwd, args.root_slib)?,
                dependency_slibs: paths(&cwd, args.dependency_slib)?,
                cone_paths: paths(&cwd, args.cone_path)?,
                sysroot,
                target: target(args.target)?,
                c_toolchain,
                final_link,
                runtime_index: args
                    .runtime_objects
                    .map(|path| absolute(&cwd, path))
                    .transpose()?,
                enable_gc_stress,
                enable_startup_stats,
                library_paths: paths(&cwd, args.library_path)?,
                output: absolute(&cwd, args.output)?,
            };
            reporter
                .linked(&scoop::link_artifacts(request)?, args.dump_plan)
                .map_err(config)?;
            Ok(CommandOutcome::Complete(true))
        }
    }
}

pub(super) fn target(explicit: Option<String>) -> BuildResult<String> {
    match explicit {
        Some(target) => Ok(target),
        None => scoop_toolchain::host_target_triple()
            .map(str::to_owned)
            .map_err(crate::cli::commands::toolchain),
    }
}
pub(super) fn absolute(cwd: &Path, path: PathBuf) -> BuildResult<PathBuf> {
    if path.as_os_str().is_empty() {
        return Err(config("path must not be empty"));
    }
    Ok(if path.is_absolute() {
        path
    } else {
        cwd.join(path)
    })
}
pub(super) fn paths(cwd: &Path, paths: Vec<PathBuf>) -> BuildResult<Vec<PathBuf>> {
    paths.into_iter().map(|path| absolute(cwd, path)).collect()
}
pub(super) fn config(error: impl std::fmt::Display) -> Box<BuildFailure> {
    BuildFailure::tool(
        scoop_source::DiagnosticCode::E2001,
        BuildFailurePhase::Request,
        error,
    )
}

pub(super) fn toolchain(error: scoop_toolchain::ToolchainError) -> Box<BuildFailure> {
    BuildFailure::toolchain(BuildFailurePhase::Request, error)
}
