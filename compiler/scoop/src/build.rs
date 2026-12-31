//! Build independent closures with a shared compilation schedule, then publish each root.
use std::path::{Path, PathBuf};

use scoop_identity::{ConeIdentity, RequestedConeKind};
use scoop_linker::RuntimeObjectSet;
use scoop_toolchain::ResolvedTargetProfile;

use crate::{
    BuildFailurePhase, GraphTarget, PreparedBuildGraph, RuntimeBuildRequest, SelectedSource,
    build_runtime, read_built_program,
};
use scoop_linker::OutputLocation;

mod bundled;
mod error;
mod executable;
mod outcome;
mod profiling;
mod request;
pub use error::*;
pub use outcome::*;
pub use request::*;

pub fn build(request: BuildRequest) -> BuildResult<BuildOutcome> {
    Ok(build_all(vec![request])?.remove(0))
}

pub fn build_all(requests: Vec<BuildRequest>) -> BuildResult<Vec<BuildOutcome>> {
    let mut graphs = Vec::new();
    let mut finishers = Vec::new();
    for request in requests {
        let (graph, finish) = prepare(request)?;
        graphs.push(graph);
        finishers.push(finish);
    }
    let sources = graphs.iter().flat_map(source_context).collect::<Vec<_>>();
    PreparedBuildGraph::execute_all(graphs)
        .map_err(|error| BuildFailure::execution(error, &sources))?
        .into_iter()
        .zip(finishers)
        .map(|(graph, finish)| finish(graph.into_outcome()))
        .collect()
}

fn prepare(
    mut request: BuildRequest,
) -> BuildResult<(
    PreparedBuildGraph,
    impl FnOnce(crate::BuildGraphOutcome) -> BuildResult<BuildOutcome>,
)> {
    let target = request.graph.target().clone();
    let vendor_root = request.graph.sysroot().as_path().join("vendor");
    let cache = request.graph.cache_root().as_path().to_owned();
    let stem = request
        .graph
        .single_file_source()
        .map(|source| sanitized_stem(source.display_path()));
    request.final_link.output_kind = if request.graph.root_kind().is_shared_root() {
        scoop_toolchain::FinalOutputKind::SharedLibrary
    } else {
        scoop_toolchain::FinalOutputKind::Executable
    };
    let uses_profile = request.graph.profile_use().is_some();
    let graph = request.graph;
    if !request.final_link.web_resources.is_empty()
        && (request.emit_slib
            || graph.root_kind() == RequestedConeKind::Library
            || target.native_profile().is_some())
    {
        return Err(BuildFailure::tool(
            scoop_source::DiagnosticCode::E2001,
            BuildFailurePhase::Request,
            "--web-resource requires a mixed Wasm application",
        ));
    }
    if request.require_executable && graph.root_kind() == RequestedConeKind::Library {
        return Err(BuildFailure::tool(
            scoop_source::DiagnosticCode::E2001,
            BuildFailurePhase::Request,
            "run requires an executable Cone; the root is a library",
        ));
    }
    if request.require_executable && graph.root_kind() == RequestedConeKind::DynamicLibrary {
        return Err(BuildFailure::tool(
            scoop_source::DiagnosticCode::E2001,
            BuildFailurePhase::Request,
            "dynamic-library requires a host; run accepts executable Cones",
        ));
    }
    if request.require_executable && graph.root_kind() == RequestedConeKind::NativeApp {
        return Err(BuildFailure::tool(
            scoop_source::DiagnosticCode::E2001,
            BuildFailurePhase::Request,
            "native-app requires a native host; run accepts executable Cones",
        ));
    }
    let bundled = bundled::collect(&graph)?;
    let mut prepared = graph.prepare().map_err(BuildFailure::preparation)?;
    let report_progress = prepared.diagnostics() == crate::DiagnosticsPolicy::Human;
    let sources = source_context(&prepared);
    let default_output = request.output.is_none();
    let output = output_path(
        &prepared,
        &request.cwd,
        request.output,
        request.target_dir,
        stem.as_deref(),
        &target,
        request.profile,
        request.emit_slib,
    )?;
    let mut output = OutputLocation::new(&output).map_err(output_error)?;
    if let Some(dumps) = request.dumps {
        prepared.observe_dumps(dumps).map_err(output_error)?;
    }
    let publish = move |graph: crate::BuildGraphOutcome| {
        let profiling = (request.profile == BuildProfile::Profiling)
            .then(|| profiling::collect(&graph))
            .transpose()?;
        let profile_use = uses_profile.then(|| profiling::collect_use(&graph));
        if request.profile_use_required
            && !profile_use
                .as_ref()
                .is_some_and(ProfileUseBuildOutput::used)
        {
            return Err(BuildFailure::tool(scoop_source::DiagnosticCode::E2001, BuildFailurePhase::ChildOutput,
                "profile feedback was not consumed by any optimization; train the current program again")
                .with_context(graph.warnings(), &sources));
        }
        let mut finish = || -> BuildResult<_> {
            let native_outputs = bundled::outputs(graph.swift_products(), &bundled)?;
            let companions = bundled::companions(&graph)?;
            if request.emit_slib || matches!(graph, crate::BuildGraphOutcome::Library { .. }) {
                let native_outputs = scoop_toolchain::native_output::publish_native_outputs(
                    native_outputs,
                    &companions,
                    &output.path().with_extension("native"),
                    &cache,
                )
                .map_err(|e| BuildFailure::tool(e.code(), BuildFailurePhase::Publication, e))?;
                output
                    .publish(
                        graph.root().artifact_locator(),
                        Some(
                            graph
                                .root()
                                .artifact()
                                .summary()
                                .artifact_fingerprint()
                                .as_array(),
                        ),
                    )
                    .map_err(output_error)?;
                if graph.root().artifact().summary().instrumentation()
                    == scoop_profile::Instrumentation::Generate
                {
                    let source = scoop_toolchain::profile_map_path(graph.root().artifact_locator());
                    let destination = scoop_toolchain::profile_map_path(output.path());
                    OutputLocation::new(&destination)
                        .map_err(output_error)?
                        .publish(
                            &source,
                            Some(
                                graph
                                    .root()
                                    .artifact()
                                    .summary()
                                    .artifact_fingerprint()
                                    .as_array(),
                            ),
                        )
                        .map_err(output_error)?;
                }
                return Ok((None, native_outputs));
            }
            let function_order = if request.profile_function_layout {
                scoop_profile::function_order(
                    graph
                        .artifacts()
                        .iter()
                        .filter_map(|n| n.profile_use())
                        .flat_map(|summary| &summary.hot_calls),
                )
            } else {
                Vec::new()
            };
            let linked = executable::get(executable::Request {
                graph: &graph,
                report_progress,
                runtime: &request.runtime,
                target: &target,
                cache: &cache,
                profile: request.profile,
                options: &request.final_link,
                libraries: &request.library_paths,
                vendor_root: &vendor_root,
                enable_gc_stress: request.enable_gc_stress,
                enable_startup_stats: request.enable_startup_stats,
                output: output.path(),
                native_outputs,
                companions,
                bundled: &bundled,
                function_order: &function_order,
            })?;
            if default_output && linked.layout == scoop_linker::OutputLayout::WebApplication {
                output = OutputLocation::new(&output.path().with_extension("web"))
                    .map_err(output_error)?;
            }
            if let Some(file) = &linked.debug_file {
                OutputLocation::new(&file.kind.output_path(output.path()))
                    .map_err(output_error)?
                    .publish(&file.path, Some(&linked.result_key))
                    .map_err(output_error)?;
            }
            let summary = graph.root().artifact().summary();
            if summary.cone().kind() == scoop_slib::ConeKind::DynamicLibrary {
                let slib = output
                    .path()
                    .with_file_name(format!("{}.slib", summary.cone().coordinate().name()));
                if slib == output.path() {
                    return Err(output_error(
                        "dynamic library and .slib output paths coincide",
                    ));
                }
                OutputLocation::new(&slib)
                    .map_err(output_error)?
                    .publish(
                        graph.root().artifact_locator(),
                        Some(summary.artifact_fingerprint().as_array()),
                    )
                    .map_err(output_error)?;
            }
            for library in linked.import_library.iter().chain(&linked.shared_files) {
                let destination = output
                    .path()
                    .parent()
                    .expect("output has a parent")
                    .join(library.file_name().expect("import library has a basename"));
                OutputLocation::new(&destination)
                    .map_err(output_error)?
                    .publish(library, Some(&linked.result_key))
                    .map_err(output_error)?;
            }
            let deployed = scoop_toolchain::native_output::deploy_native_resources(
                &linked.native_outputs,
                output.path(),
                &cache,
            )
            .map_err(output_error)?;
            output
                .publish_resources(
                    &linked.path,
                    Some(&linked.result_key),
                    linked.layout,
                    &request.final_link.web_resources,
                )
                .map_err(output_error)?;
            let executable = if deployed.is_empty()
                && linked.shared_files.is_empty()
                && request.final_link.web_resources.is_empty()
            {
                linked.path
            } else {
                output.path().to_owned()
            };
            Ok((
                Some((
                    linked.runtime_index,
                    linked.fingerprint,
                    executable,
                    linked.layout,
                )),
                deployed,
            ))
        };
        let (executable, native_outputs) =
            finish().map_err(|error| error.with_context(graph.warnings(), &sources))?;
        let build = BuiltArtifacts {
            invocation: request.invocation,
            output: output.path().to_owned(),
            native_outputs,
            profile: request.profile,
            graph,
            sources,
            profiling,
            profile_use,
        };
        let shared_root = build
            .graph
            .root()
            .artifact()
            .summary()
            .cone()
            .kind()
            .is_shared_root();
        Ok(match executable {
            None if request.emit_slib => BuildOutcome::Artifact(build),
            None => BuildOutcome::Library(build),
            Some((Some(runtime_index), link_plan_fingerprint, library, _)) if shared_root => {
                BuildOutcome::SharedLibrary {
                    build,
                    library,
                    runtime_index,
                    link_plan_fingerprint,
                }
            }
            Some((runtime_index, link_plan_fingerprint, executable, layout)) => {
                BuildOutcome::Executable {
                    layout,
                    build,
                    executable,
                    runtime_index,
                    link_plan_fingerprint,
                }
            }
        })
    };
    Ok((prepared, publish))
}

#[allow(clippy::too_many_arguments)]
fn runtime_input(
    input: &RuntimeInput,
    target: &ResolvedTargetProfile,
    cache: &Path,
    final_link: &scoop_toolchain::FinalLinkOptions,
    vendor_root: &Path,
    enable_gc_stress: bool,
    enable_startup_stats: bool,
    enable_profiling: bool,
) -> BuildResult<(RuntimeObjectSet, PathBuf, Vec<PathBuf>)> {
    let failure =
        |code, message: String| BuildFailure::tool(code, BuildFailurePhase::RuntimeBuild, message);
    let link_failure = |error| {
        let mut failure = BuildFailure::link(error);
        failure.phase = BuildFailurePhase::RuntimeBuild;
        failure
    };
    match input {
        RuntimeInput::Engine => Err(failure(
            scoop_source::DiagnosticCode::E2001,
            "native link requires runtime objects".into(),
        )),
        RuntimeInput::ObjectIndex(index) => {
            let objects = RuntimeObjectSet::read_index(
                index,
                target.lir_target(),
                target.c_bridge_toolchain().profile(),
            )
            .map_err(|error| link_failure(error).at_host(index))?;
            objects
                .require_gc_stress(enable_gc_stress)
                .map_err(link_failure)?;
            objects
                .require_startup_stats(enable_startup_stats)
                .map_err(link_failure)?;
            objects
                .require_profiling(enable_profiling)
                .map_err(link_failure)?;
            let mut paths = objects.input_paths().to_vec();
            paths.push(index.clone());
            Ok((objects, index.clone(), paths))
        }
        RuntimeInput::SourceRoot(root) => {
            let unwind = if target.backend().contract().unwind_provider
                == scoop_lir::UnwindProviderV1::DarwinLibSystem
            {
                final_link.unwind_prefix.clone()
            } else {
                Some(
                    scoop_toolchain::selected_unwind_prefix(
                        target.lir_target(),
                        final_link.sysroot.as_deref(),
                        final_link.unwind_prefix.as_deref(),
                    )
                    .map_err(|error| failure(error.code(), error.to_string()))?,
                )
            };
            let profile_runtime = if enable_profiling {
                let sysroot = scoop_toolchain::configured_sysroot_root(final_link.sysroot.clone())
                    .map_err(|e| failure(e.code(), e.to_string()))?;
                Some(scoop_toolchain::profiling_runtime_archive(
                    &sysroot,
                    target.lir_target(),
                ))
            } else {
                None
            };
            let runtime = build_runtime(RuntimeBuildRequest {
                target,
                runtime_root: root,
                vendor_root,
                cache_root: cache,
                optimization: Default::default(),
                enable_gc_stress,
                enable_startup_stats,
                profile_runtime: profile_runtime.as_deref(),
                unwind_prefix: unwind.as_deref(),
            })
            .map_err(|error| failure(error.code(), error.to_string()))?;
            let index = runtime.index().to_owned();
            let paths = runtime.input_paths().to_vec();
            Ok((runtime.into_objects(), index, paths))
        }
    }
}

fn source_context(prepared: &PreparedBuildGraph) -> Vec<SelectedSource> {
    let mut sources = Vec::new();
    for identity in prepared.dependency_first() {
        if let Some(manifest) = prepared.source_input(*identity) {
            sources.extend(manifest.sources().cloned());
        }
        if let Some(single) = prepared.single_file_input(*identity) {
            sources.push(single.source().clone());
        }
    }
    sources
}

#[allow(clippy::too_many_arguments)]
fn output_path(
    graph: &PreparedBuildGraph,
    cwd: &Path,
    output: Option<PathBuf>,
    target_dir: Option<PathBuf>,
    stem: Option<&str>,
    target: &GraphTarget,
    profile: BuildProfile,
    emit_slib: bool,
) -> BuildResult<PathBuf> {
    if let Some(output) = output {
        return Ok(output);
    }
    let (root, mut name) = if graph.root_identity() == ConeIdentity::SINGLE_FILE {
        (cwd.to_owned(), stem.unwrap_or("program").to_owned())
    } else {
        let manifest = graph.source_input(graph.root_identity()).ok_or_else(|| {
            BuildFailure::tool(
                scoop_source::DiagnosticCode::ICE2201,
                BuildFailurePhase::Publication,
                "manifest root has no captured manifest",
            )
        })?;
        let root = manifest
            .manifest_locator()
            .parent()
            .ok_or_else(|| {
                BuildFailure::tool(
                    scoop_source::DiagnosticCode::ICE2201,
                    BuildFailurePhase::Publication,
                    "manifest has no parent directory",
                )
            })?
            .to_owned();
        let name = manifest.coordinate().name().to_owned();
        (root, name)
    };
    if emit_slib || graph.root_kind() == RequestedConeKind::Library {
        name.push_str(".slib");
    } else if let Some(native) = target.native_profile() {
        if graph.root_kind().is_shared_root() {
            name = match native.native_object_format() {
                scoop_lir::NativeObjectFormat::MachO64 => format!("lib{name}.dylib"),
                scoop_lir::NativeObjectFormat::Wasm => format!("{name}.wasm"),
                scoop_lir::NativeObjectFormat::Elf32 | scoop_lir::NativeObjectFormat::Elf64 => {
                    format!("lib{name}.so")
                }
                scoop_lir::NativeObjectFormat::Coff64
                    if graph.root_kind() == RequestedConeKind::DynamicLibrary =>
                {
                    format!("lib{name}.dll")
                }
                scoop_lir::NativeObjectFormat::Coff64 => format!("{name}.dll"),
            };
        } else if native.native_object_format() == scoop_lir::NativeObjectFormat::Wasm {
            name.push_str(".wasm");
        } else if scoop_target_data::definition(native.id())
            .is_some_and(|t| t.final_link.is_windows())
        {
            name.push_str(".exe");
        }
    } else {
        name.push_str(".wasm");
    }
    let mut directory = target_dir
        .unwrap_or_else(|| root.join("target"))
        .join(target.canonical_triple())
        .join(profile.as_str());
    if let Some(manifest) = graph.source_input(graph.root_identity()) {
        directory.push(manifest.coordinate().group());
        directory.push(manifest.coordinate().name());
    }
    if graph.compilation_purpose(graph.root_identity()) == scoop_protocol::CompilationPurpose::Test
    {
        directory.push("tests");
    }
    Ok(directory.join(name))
}

fn sanitized_stem(path: &Path) -> String {
    let bytes = path.file_stem().unwrap_or_default().as_encoded_bytes();
    let stem: String = bytes
        .iter()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"._-".contains(byte) {
                *byte as char
            } else {
                '_'
            }
        })
        .collect();
    if matches!(stem.as_str(), "" | "." | "..") {
        "program".to_owned()
    } else {
        stem
    }
}

fn output_error(error: impl std::fmt::Display) -> Box<BuildFailure> {
    BuildFailure::tool(
        scoop_source::DiagnosticCode::E2201,
        BuildFailurePhase::Publication,
        error,
    )
}
