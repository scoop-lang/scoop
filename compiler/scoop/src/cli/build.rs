use std::path::PathBuf;

use scoop::{
    ArtifactSearchRoot, BuildContext, BuildProfile, BuildRequest, BuildResult, DiagnosticsPolicy,
    GraphTarget, PairedScoopcLocator, RuntimeInput, TrustedSysrootRoot,
};
use scoop_protocol::{CompilationPurpose, package::PackageMemberSelectionV1};

use super::args::BuildOptions;
use super::commands::{absolute, config, paths, target};
use super::package_manager::{PrepareInput, prepare};

pub(super) struct Plan {
    pub requests: Vec<BuildRequest>,
    pub install: Option<scoop_protocol::package::InstallEntriesV1>,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn plan(
    args: BuildOptions,
    sysroot: Option<PathBuf>,
    package_manager: Option<PathBuf>,
    output: Option<PathBuf>,
    purpose: CompilationPurpose,
    require_executable: bool,
    enable_gc_stress: bool,
    enable_startup_stats: bool,
    diagnostics: DiagnosticsPolicy,
    install: Option<PackageMemberSelectionV1>,
) -> BuildResult<Plan> {
    let cwd = std::env::current_dir().map_err(config)?;
    let args = args.normalized(&cwd)?;
    let mut saved_options = args.clone();
    let saved_package_manager = super::package_manager::executable(&cwd, package_manager.clone())?;
    let generators = scoop_toolchain::GeneratorPrograms::from_cli(&args.generators, &cwd)
        .map_err(crate::cli::commands::toolchain)?;
    let triple = target(args.target)?;
    let selection = scoop_toolchain::select_compilation_target(&triple)
        .map_err(crate::cli::commands::toolchain)?;
    let profile = args.profile.unwrap_or(if args.release {
        BuildProfile::Release
    } else {
        BuildProfile::Debug
    });
    if args.profile_use.is_some() && profile != BuildProfile::Release {
        return Err(config(
            "--profile-use requires --profile release (or --release)",
        ));
    }
    if !args.rebuild_cones.is_empty() && profile == BuildProfile::Debug {
        return Err(config(
            "--rebuild-cone requires a profiling or release build",
        ));
    }
    if args.profile_counter_layout.is_some() && profile != BuildProfile::Profiling {
        return Err(config(
            "--profile-counter-layout requires a profiling build",
        ));
    }
    if args.profile_copy_lengths && args.profile_use.is_none() {
        return Err(config("--profile-copy-lengths requires a feedback build"));
    }
    if args.profile_callable_targets && args.profile_use.is_none() {
        return Err(config(
            "--profile-callable-targets requires a feedback build",
        ));
    }
    if args.profile_loop_unroll && args.profile_use.is_none() {
        return Err(config("--profile-loop-unroll requires a feedback build"));
    }
    if args.profile_switch_weights && args.profile_use.is_none() {
        return Err(config("--profile-switch-weights requires a feedback build"));
    }
    let profile_use = args
        .profile_use
        .map(|path| absolute(&cwd, path))
        .transpose()?;
    if args.optimizer.is_some() && profile == BuildProfile::Debug {
        return Err(config("--opt requires the release build profile"));
    }
    let native = selection.native().is_some();
    let debug_info = args.debug_info.unwrap_or(if !native {
        scoop_lir::DebugInfoLevel::None
    } else {
        match profile {
            BuildProfile::Debug => scoop_lir::DebugInfoLevel::Full,
            BuildProfile::Release => scoop_lir::DebugInfoLevel::None,
            BuildProfile::Profiling => scoop_lir::DebugInfoLevel::LineTables,
        }
    });
    if !native
        && (profile == BuildProfile::Profiling
            || profile_use.is_some()
            || !args.rebuild_cones.is_empty()
            || enable_gc_stress
            || enable_startup_stats
            || args.runtime_objects.is_some()
            || args.runtime_root.is_some()
            || debug_info != scoop_lir::DebugInfoLevel::None)
    {
        return Err(config(
            "Wasm GC does not accept PGO, native runtime, stress or debug options",
        ));
    }
    let sysroot = absolute(
        &cwd,
        scoop_toolchain::configured_sysroot_root(sysroot)
            .map_err(crate::cli::commands::toolchain)?,
    )?;
    let system_library_root = args
        .system_library_root
        .map(|root| absolute(&cwd, root))
        .transpose()?
        .unwrap_or_else(|| {
            scoop_toolchain::system_library_root(
                &sysroot,
                selection,
                profile.instrumentation(),
                profile_use.is_some(),
            )
        });
    let search = paths(&cwd, args.cone_path)?;
    let swift = args.packages.swift_options(
        args.native
            .swift_toolchain
            .clone()
            .map(|path| absolute(&cwd, path))
            .transpose()?,
    );
    let registry_install = matches!(install, Some(PackageMemberSelectionV1::Install { .. }));
    let mut inputs = prepare(PrepareInput {
        install,
        diagnostics,
        require_native: true,
        cwd: &cwd,
        input: args.root_input,
        options: args.packages,
        executable: package_manager,
        purpose,
        target: selection.canonical_triple(),
        sysroot: &sysroot,
        rebuild_cones: &args.rebuild_cones,
        system_library_root: Some(&system_library_root),
        search: &search,
    })?;
    let target_dir = inputs.target_root(&cwd, args.target_dir)?;
    let (c_toolchain, mut final_link) = args.native.resolve(&cwd, &sysroot)?;
    let native_sysroot = c_toolchain.native_sysroot.as_deref();
    let cache = if registry_install {
        // Nesting native scratch directories under registry/<hash>/install/... can
        // exceed the Windows working directory limit when starting clang-cl.
        let root = scoop_toolchain::configured_cache_root(args.cache_dir, native_sysroot)
            .map_err(super::commands::toolchain)?;
        scoop::ArtifactCacheRoot::new(absolute(&cwd, root)?).map_err(config)?
    } else {
        super::paths::build_cache(
            &cwd,
            &target_dir,
            selection.canonical_triple(),
            profile,
            args.cache_dir,
            native_sysroot,
        )?
    };
    let compiler = match args.scoopc {
        Some(path) => absolute(&cwd, path)?,
        None => scoop_toolchain::installed_host_tool("scoopc")
            .map_err(crate::cli::commands::toolchain)?,
    };
    if !native && final_link.requires_native_linker() {
        return Err(config(
            "Wasm GC does not accept native link, debug or stack trace options",
        ));
    }
    final_link.emit_debug_file |= debug_info != scoop_lir::DebugInfoLevel::None;
    let target = GraphTarget::requested(super::native::target_request(triple, &c_toolchain)?)
        .map_err(config)?;
    if args.profile_function_layout
        && (profile_use.is_none()
            || target
                .native_profile()
                .is_none_or(|p| p.native_object_format() != scoop_lir::NativeObjectFormat::MachO64))
    {
        return Err(config(
            "--profile-function-layout requires a Darwin feedback build",
        ));
    }
    let runtime = if let Some(native) = target.native_profile() {
        match (args.runtime_objects, args.runtime_root) {
            (Some(index), _) => RuntimeInput::ObjectIndex(absolute(&cwd, index)?),
            (_, Some(root)) => RuntimeInput::SourceRoot(absolute(&cwd, root)?),
            (None, None) => RuntimeInput::ObjectIndex(if profile == BuildProfile::Profiling {
                scoop_toolchain::default_profiling_runtime_index(
                    &sysroot,
                    native,
                    enable_gc_stress,
                    enable_startup_stats,
                )
            } else {
                scoop_toolchain::default_runtime_index(
                    &sysroot,
                    native,
                    enable_gc_stress,
                    enable_startup_stats,
                )
            }),
        }
    } else {
        RuntimeInput::Engine
    };
    let profile_libraries = if args.rebuild_cones.is_empty() {
        None
    } else {
        Some(scoop::ProfileLibraries {
            cones: args.rebuild_cones.into_iter().collect(),
            cache_root: scoop::ArtifactCacheRoot::new(scoop_toolchain::versioned_cache_root(
                target_dir.join("pgo-libraries").join(profile.as_str()),
                c_toolchain.native_sysroot.as_deref(),
            ))
            .map_err(config)?,
            package_manager: saved_package_manager.clone(),
        })
    };
    let context = BuildContext {
        artifact_search_roots: search
            .into_iter()
            .map(ArtifactSearchRoot::new)
            .collect::<Result<_, _>>()
            .map_err(config)?,
        cache_root: cache,
        sysroot: TrustedSysrootRoot::new(sysroot).map_err(config)?,
        system_library_root,
        target,
        compiler: PairedScoopcLocator::new(compiler).map_err(config)?,
        diagnostics,
        optimization: profile.optimization(),
        optimizer: args.optimizer.unwrap_or_default(),
        debug_info,
        export_ir: args.export_ir,
        instrumentation: profile.instrumentation(),
        profile_optimizations: scoop_profile::ProfileOptimizations {
            counter_layout: args.profile_counter_layout.unwrap_or_default(),
            switch_weights: args.profile_switch_weights,
            loop_unroll: args.profile_loop_unroll,
            callable_targets: args.profile_callable_targets,
            copy_lengths: args.profile_copy_lengths,
        },
        profile_libraries,
        profile_use,
        purpose,
        jobs: args.jobs.unwrap_or_else(|| {
            std::thread::available_parallelism().unwrap_or(std::num::NonZeroUsize::MIN)
        }),
        generators,
        cone_generators: Default::default(),
        swift,
    };
    let install = inputs.take_install();
    let graphs = inputs.graphs(context)?;
    if output.is_some() && graphs.len() != 1 {
        return Err(config("-o requires exactly one selected root"));
    }
    if purpose == CompilationPurpose::Test
        && graphs
            .iter()
            .any(|graph| graph.root_identity() == scoop_identity::ConeIdentity::SINGLE_FILE)
    {
        return Err(config("test requires a manifest Cone"));
    }
    let output = output.map(|path| absolute(&cwd, path)).transpose()?;
    let libraries = paths(&cwd, args.library_path)?;
    saved_options.target = Some(selection.canonical_triple().to_owned());
    saved_options.profile = Some(profile);
    saved_options.release = false;
    let requests = graphs
        .into_iter()
        .map(|graph| {
            let mut options = saved_options.clone();
            options.root_input = Some(
                graph
                    .root_source_path()
                    .ok_or_else(|| config("build root must have a source input"))?
                    .to_owned(),
            );
            options.packages.members = Default::default();
            if let Some(minimum) = graph.target().apple_minimum_os()
                && let Some(platform) = scoop_target_data::definition(selection.id())
                    .and_then(|target| target.apple_platform())
            {
                options.native.deployment =
                    scoop_toolchain::AppleDeploymentOptions::for_platform(platform, minimum);
            }
            options.scoopc = Some(graph.compiler().as_path().to_owned());
            let path = |value: &std::path::Path| {
                scoop_protocol::HostPathCarrier::from_path(value).map_err(config)
            };
            let invocation = scoop::options::BuildInvocation {
                cwd: path(&cwd)?,
                sysroot: path(graph.sysroot().as_path())?,
                package_manager: path(&saved_package_manager)?,
                enable_gc_stress,
                enable_startup_stats,
                effective_debug_info: debug_info.as_str().to_owned(),
                options,
            };
            Ok(BuildRequest {
                invocation: Some(invocation),
                graph,
                profile,
                cwd: cwd.clone(),
                output: output.clone(),
                emit_slib: false,
                target_dir: Some(target_dir.clone()),
                runtime: runtime.clone(),
                enable_gc_stress,
                enable_startup_stats,
                final_link: final_link.clone(),
                library_paths: libraries.clone(),
                dumps: None,
                require_executable,
                profile_use_required: args.profile_use_required,
                profile_function_layout: args.profile_function_layout,
            })
        })
        .collect::<BuildResult<_>>()?;
    Ok(Plan { requests, install })
}
