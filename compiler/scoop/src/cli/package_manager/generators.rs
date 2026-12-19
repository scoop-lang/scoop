//! Compile PM-selected host tools without installing them or adding target edges.

use crate::cli::commands::{config, toolchain};
use scoop::{
    BuildContext, BuildOutcome, BuildProfile, BuildRequest, BuildResult, BuildRootInput,
    GraphTarget, ResolvedBuildGraph, RuntimeInput, options::NativeOptions,
};
use scoop_protocol::{CompilationPurpose, package::PreparedResolutionV1};
use std::path::PathBuf;

pub(super) fn load(
    mut resolution: PreparedResolutionV1,
    mut context: BuildContext,
) -> BuildResult<ResolvedBuildGraph> {
    for node in &mut resolution.nodes {
        if node.build_dependencies.is_empty() {
            continue;
        }
        let mut programs = context.generators.clone();
        for (name, tool) in std::mem::take(&mut node.build_dependencies) {
            if !programs.has_binding(&name) {
                programs.bind_dependency(name, build(tool, &context)?);
            }
        }
        context
            .cone_generators
            .insert(node.cone.coordinate().identity().map_err(config)?, programs);
    }
    let root = BuildRootInput::prepared(resolution).map_err(config)?;
    ResolvedBuildGraph::load(root, context)
}

fn build(tool: PreparedResolutionV1, parent: &BuildContext) -> BuildResult<PathBuf> {
    let triple = scoop_toolchain::host_target_triple().map_err(toolchain)?;
    if tool.target != triple {
        return Err(config(format!(
            "expected a generator for {triple}, got {}",
            tool.target
        )));
    }
    let cwd = std::env::current_dir().map_err(config)?;
    let sysroot = parent.sysroot.as_path();
    let (tools, final_link) = NativeOptions::default().resolve(&cwd, sysroot)?;
    let target =
        GraphTarget::requested(tools.request(triple.into()).map_err(toolchain)?).map_err(config)?;
    let native = target
        .native_profile()
        .ok_or_else(|| config("generators require a native host"))?;
    let runtime = RuntimeInput::ObjectIndex(scoop_toolchain::default_runtime_index(
        sysroot, native, false, false,
    ));
    let profile = BuildProfile::Release;
    let target_dir = parent
        .cache_root
        .as_path()
        .join("build-dependencies")
        .join(tool.coordinate.version());
    let context = BuildContext {
        artifact_search_roots: Vec::new(),
        cache_root: parent.cache_root.clone(),
        sysroot: parent.sysroot.clone(),
        system_library_root: scoop_toolchain::library_root(sysroot, triple),
        target,
        compiler: parent.compiler.clone(),
        diagnostics: parent.diagnostics,
        optimization: profile.optimization(),
        optimizer: Default::default(),
        debug_info: scoop_lir::DebugInfoLevel::None,
        export_ir: scoop_protocol::IrTemplateExport::Default,
        instrumentation: profile.instrumentation(),
        profile_optimizations: Default::default(),
        profile_libraries: None,
        profile_use: None,
        purpose: CompilationPurpose::Production,
        jobs: parent.jobs,
        generators: parent.generators.clone(),
        cone_generators: Default::default(),
        swift: parent.swift.clone(),
    };
    let outcome = scoop::build(BuildRequest {
        graph: load(tool, context)?,
        invocation: None,
        profile,
        cwd,
        target_dir: Some(target_dir),
        output: None,
        emit_slib: false,
        runtime,
        enable_gc_stress: false,
        enable_startup_stats: false,
        final_link,
        library_paths: Vec::new(),
        dumps: None,
        require_executable: true,
        profile_use_required: false,
        profile_function_layout: false,
    })?;
    match outcome {
        BuildOutcome::Executable { executable, .. } => Ok(executable),
        _ => Err(config("build dependency did not produce a host executable")),
    }
}
