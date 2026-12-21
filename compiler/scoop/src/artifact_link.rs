//! Resolve an exact artifact closure without source discovery or compiler probes.
use std::path::PathBuf;

use scoop_linker::{ResolvedLinkPlanFingerprint, RuntimeObjectSet, link_program};
use scoop_slib::{ArtifactFile, ArtifactManifestSummaryV1};
use scoop_toolchain::ResolvedTargetProfile;

use crate::{BuildFailure, BuildFailurePhase, BuildResult};
use scoop_linker::OutputLocation;

mod resolve;

pub struct LinkRequest {
    pub cache_dir: PathBuf,
    pub root_slib: PathBuf,
    pub dependency_slibs: Vec<PathBuf>,
    pub cone_paths: Vec<PathBuf>,
    pub sysroot: PathBuf,
    pub target: String,
    pub c_toolchain: scoop_toolchain::CToolchainOptions,
    pub final_link: scoop_toolchain::FinalLinkOptions,
    pub runtime_index: Option<PathBuf>,
    pub enable_gc_stress: bool,
    pub enable_startup_stats: bool,
    pub library_paths: Vec<PathBuf>,
    pub output: PathBuf,
}

#[derive(Debug)]
pub struct LocatedLinkArtifact {
    pub path: PathBuf,
    pub file: ArtifactFile,
    pub summary: ArtifactManifestSummaryV1,
}

#[derive(Debug)]
pub struct LinkOutcome {
    pub layout: scoop_linker::OutputLayout,
    pub output: PathBuf,
    pub root: LocatedLinkArtifact,
    pub dependencies: Vec<LocatedLinkArtifact>,
    pub runtime_index: Option<PathBuf>,
    pub link_plan_fingerprint: ResolvedLinkPlanFingerprint,
    pub link_plan: String,
    pub native_outputs: Vec<scoop_toolchain::NativeLibraryOutput>,
}

pub fn link_artifacts(request: LinkRequest) -> BuildResult<LinkOutcome> {
    let selection = scoop_toolchain::select_compilation_target(&request.target)
        .map_err(|error| failure(error.code(), error))?;
    let (root, dependencies) = resolve::artifacts(&request, selection)?;
    let inputs = dependencies
        .iter()
        .map(|artifact| &artifact.file)
        .collect::<Vec<_>>();
    if let scoop_lir::CompilationTarget::WasmGc(target) = selection {
        scoop_linker::check_wasm_link_options(
            &request.c_toolchain,
            &request.final_link,
            request.runtime_index.as_deref(),
            request.enable_gc_stress,
            request.enable_startup_stats,
        )
        .map_err(BuildFailure::link)?;
        let linked = scoop_linker::link_wasm(
            &root.file,
            &inputs,
            target,
            &request.c_toolchain,
            scoop_linker::WasmInputs {
                library_paths: &request.library_paths,
                outputs: &[],
                resources: &request.final_link.web_resources,
            },
            &request.output,
        )
        .map_err(BuildFailure::link)?;
        return Ok(LinkOutcome {
            layout: linked.layout,
            output: linked.path,
            root,
            dependencies,
            runtime_index: None,
            link_plan_fingerprint: linked.fingerprint,
            link_plan: linked.plan_dump,
            native_outputs: linked.native_outputs,
        });
    }
    let target = ResolvedTargetProfile::resolve_with(&request.target, &request.c_toolchain)
        .map_err(|error| failure(error.code(), error))?;
    let closure =
        scoop_slib::read_program_link_closure(&root.file, &inputs, target.lir_target_selection())
            .map_err(|error| read_failure(error, &root, &dependencies))?;
    let profile =
        scoop_linker::resolve_program_link_profile(&closure, &target, &request.final_link)
            .map_err(BuildFailure::link)?;
    let runtime_index = request.runtime_index.clone().unwrap_or_else(|| {
        scoop_toolchain::default_runtime_index(
            &request.sysroot,
            target.lir_target(),
            request.enable_gc_stress,
            request.enable_startup_stats,
        )
    });
    let runtime = RuntimeObjectSet::read_index(
        &runtime_index,
        profile.target(),
        profile.startup_toolchain().profile(),
    )
    .map_err(BuildFailure::link)?;
    runtime
        .require_gc_stress(request.enable_gc_stress)
        .map_err(BuildFailure::link)?;
    runtime
        .require_startup_stats(request.enable_startup_stats)
        .map_err(BuildFailure::link)?;
    let output = OutputLocation::new(&request.output)
        .map_err(|error| failure(scoop_source::DiagnosticCode::E2201, error))?;
    let directory = tempfile::Builder::new()
        .prefix(".scoop-link-output-")
        .tempdir_in(output.parent())
        .map_err(|error| failure(scoop_source::DiagnosticCode::E2201, error))?;
    let linked = link_program(
        &closure,
        &runtime,
        &profile,
        scoop_linker::ProgramLinkOptions {
            function_order: &[],
            native_outputs: &[],
            keep_symbols: request.final_link.keep_symbols,
            emit_debug_file: request.final_link.emit_debug_file,
            enable_stack_trace: request.final_link.enable_stack_trace.unwrap_or(false),
        },
        &request.library_paths,
        &directory.path().join(
            output
                .path()
                .file_name()
                .expect("resolved output has a basename"),
        ),
        &request.cache_dir,
    )
    .map_err(BuildFailure::link)?;
    if let Some(file) = &linked.debug_file {
        OutputLocation::new(&file.kind.output_path(output.path()))
            .map_err(|error| failure(scoop_source::DiagnosticCode::E2201, error))?
            .publish(&file.path, None)
            .map_err(|error| failure(scoop_source::DiagnosticCode::E2201, error))?;
    }
    for file in linked.import_library.iter().chain(&linked.shared_files) {
        let name = file.file_name().expect("import library has a basename");
        OutputLocation::new(&output.parent().join(name))
            .map_err(|error| failure(scoop_source::DiagnosticCode::E2201, error))?
            .publish(file, None)
            .map_err(|error| failure(scoop_source::DiagnosticCode::E2201, error))?;
    }
    let native_outputs = scoop_toolchain::native_output::deploy_native_resources(
        &linked.native_outputs,
        output.path(),
        &request.cache_dir,
    )
    .map_err(|error| failure(error.code(), error))?;
    output
        .publish(&linked.path, None)
        .map_err(|error| failure(scoop_source::DiagnosticCode::E2201, error))?;
    Ok(LinkOutcome {
        layout: linked.layout,
        native_outputs,
        output: output.path().to_owned(),
        root,
        dependencies,
        runtime_index: Some(runtime_index),
        link_plan_fingerprint: linked.fingerprint,
        link_plan: linked.plan_dump,
    })
}

fn failure(code: scoop_source::DiagnosticCode, error: impl std::fmt::Display) -> Box<BuildFailure> {
    BuildFailure::tool(code, BuildFailurePhase::FinalLink, error)
}

fn read_failure(
    error: scoop_slib::ProgramLinkReadError,
    root: &LocatedLinkArtifact,
    dependencies: &[LocatedLinkArtifact],
) -> Box<BuildFailure> {
    let Some(identity) = error.artifact() else {
        return failure(error.code(), error);
    };
    let Some(artifact) = std::iter::once(root)
        .chain(dependencies)
        .find(|artifact| artifact.summary.cone().identity() == identity)
    else {
        return BuildFailure::tool(
            scoop_source::DiagnosticCode::ICE2201,
            BuildFailurePhase::FinalLink,
            format!(
                "Link diagnostic references an artifact outside its inputs: {identity}: {error}"
            ),
        );
    };
    failure(error.code(), &error).at_artifact(&artifact.path, error.semantic_path())
}
