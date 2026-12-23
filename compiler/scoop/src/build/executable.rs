//! Reuse a completed executable before reading Link artifacts or preparing tools.
use super::*;
use fs4::FileExt;
use scoop_linker::ResolvedLinkPlanFingerprint;
use scoop_toolchain::NativeInputMetadata;
use std::collections::BTreeSet;

mod key;
mod record;

#[cfg(test)]
mod tests;

pub(super) struct Request<'a> {
    pub graph: &'a crate::BuildGraphOutcome,
    pub report_progress: bool,
    pub function_order: &'a [String],
    pub runtime: &'a RuntimeInput,
    pub target: &'a GraphTarget,
    pub cache: &'a Path,
    pub profile: crate::BuildProfile,
    pub options: &'a scoop_toolchain::FinalLinkOptions,
    pub libraries: &'a [PathBuf],
    pub vendor_root: &'a Path,
    pub enable_gc_stress: bool,
    pub enable_startup_stats: bool,
    pub output: &'a Path,
    pub native_outputs: Vec<scoop_toolchain::NativeLibraryOutput>,
    pub companions: scoop_toolchain::native_output::NativeCompanions,
    pub bundled: &'a std::collections::BTreeMap<String, PathBuf>,
}

impl Request<'_> {
    fn wasm_tools(&self) -> BuildResult<scoop_toolchain::CToolchainOptions> {
        let tools = self
            .target
            .request()
            .map_err(|cause| failure(cause.code(), cause))?;
        scoop_toolchain::CToolchainOptions::from_request(&tools)
            .map_err(|cause| failure(cause.code(), cause))
    }

    fn keep_symbols(&self) -> bool {
        self.options.keep_symbols || self.profile == crate::BuildProfile::Debug
    }

    fn emit_debug_file(&self) -> bool {
        self.options.emit_debug_file
    }

    fn enable_stack_trace(&self) -> bool {
        self.options
            .stack_trace_enabled(self.profile.optimization())
    }
}

pub(super) struct Executable {
    pub layout: scoop_linker::OutputLayout,
    pub path: PathBuf,
    pub runtime_index: Option<PathBuf>,
    pub debug_file: Option<scoop_linker::DebugFile>,
    pub import_library: Option<PathBuf>,
    pub shared_files: Vec<PathBuf>,
    pub fingerprint: ResolvedLinkPlanFingerprint,
    pub result_key: [u8; 32],
    pub native_outputs: Vec<scoop_toolchain::NativeLibraryOutput>,
}

pub(super) fn get(request: Request<'_>) -> BuildResult<Executable> {
    let key = key::of(&request)?;
    let namespace = request.cache.join("final-products-v16");
    let entry = namespace.join(format!("{key}.json"));
    if let Some(mut executable) = record::load(&entry)? {
        refresh_outputs(&mut executable, &request.native_outputs);
        return Ok(executable);
    }
    std::fs::create_dir_all(&namespace).map_err(link_io_error)?;
    let lock = crate::cache::open_build_lock(&namespace.join(format!("{key}.lock")))
        .map_err(link_io_error)?;
    FileExt::lock(&lock).map_err(link_io_error)?;
    scoop_process::check_interrupted().map_err(link_io_error)?;
    if let Some(mut executable) = record::load(&entry)? {
        refresh_outputs(&mut executable, &request.native_outputs);
        return Ok(executable);
    }
    let progress = request
        .report_progress
        .then(|| {
            let cone = request.graph.root().artifact().summary().cone();
            crate::progress::BuildProgress::start("Linking", cone.coordinate().to_string())
        })
        .transpose()
        .map_err(link_io_error)?;
    let result = link(request, &namespace, key, &entry);
    if let Some(progress) = progress {
        progress
            .finish(if result.is_ok() {
                "Linked"
            } else {
                "Failed linking"
            })
            .map_err(link_io_error)?;
    }
    result
}

fn link_io_error(error: std::io::Error) -> Box<BuildFailure> {
    failure(scoop_source::DiagnosticCode::E2201, error)
}

fn link(
    mut request: Request<'_>,
    namespace: &Path,
    key: scoop_wire::Digest256,
    entry: &Path,
) -> BuildResult<Executable> {
    scoop_process::check_interrupted().map_err(link_io_error)?;
    request
        .companions
        .append_to(&mut request.native_outputs)
        .map_err(|error| failure(error.code(), error))?;
    let directory = tempfile::Builder::new()
        .prefix("program-")
        .tempdir_in(namespace)
        .map_err(link_io_error)?;
    let (linked, runtime_index, runtime_paths) = match request.target.lir_target_selection() {
        scoop_lir::CompilationTarget::Native(_) => link_native(&request, directory.path())?,
        scoop_lir::CompilationTarget::WasmGc(target) => {
            let (root, dependencies) = crate::program_link::program_files(request.graph.closure())
                .map_err(BuildFailure::link)?;
            let linked = scoop_linker::link_wasm(
                root,
                &dependencies,
                target,
                &request.wasm_tools()?,
                scoop_linker::WasmInputs {
                    library_paths: request.libraries,
                    outputs: &request.native_outputs,
                    resources: &[],
                },
                &directory.path().join("program"),
            )
            .map_err(BuildFailure::link)?;
            (linked, None, Vec::new())
        }
    };
    let mut paths: BTreeSet<_> = linked.input_paths.into_iter().collect();
    paths.extend(request.companions.descriptors());
    paths.extend(runtime_paths);
    let inputs = paths
        .iter()
        .map(|path| NativeInputMetadata::read(path).map_err(|error| failure(error.code(), error)))
        .collect::<BuildResult<Vec<_>>>()?;
    let result_key = publication_key(key, &inputs, linked.fingerprint)?;
    let executable = Executable {
        layout: linked.layout,
        native_outputs: linked.native_outputs,
        path: linked.path,
        runtime_index,
        debug_file: linked.debug_file,
        import_library: linked.import_library,
        shared_files: linked.shared_files,
        fingerprint: linked.fingerprint,
        result_key,
    };
    scoop_process::check_interrupted().map_err(link_io_error)?;
    record::save(entry, &executable, inputs)?;
    let _ = directory.keep();
    Ok(executable)
}

fn failure(code: scoop_source::DiagnosticCode, error: impl std::fmt::Display) -> Box<BuildFailure> {
    BuildFailure::tool(code, BuildFailurePhase::FinalLink, error)
}

fn publication_key(
    request: scoop_wire::Digest256,
    inputs: &[NativeInputMetadata],
    plan: ResolvedLinkPlanFingerprint,
) -> BuildResult<[u8; 32]> {
    let bytes = serde_json::to_vec(&(request.as_array(), inputs, plan.as_array()))
        .map_err(|error| failure(scoop_source::DiagnosticCode::ICE2201, error))?;
    Ok(*scoop_wire::sha256(&bytes).as_array())
}

fn refresh_outputs(executable: &mut Executable, current: &[scoop_toolchain::NativeLibraryOutput]) {
    for output in &mut executable.native_outputs {
        if let Some(updated) = current
            .iter()
            .find(|candidate| candidate.name == output.name)
        {
            *output = updated.clone();
        }
    }
}

fn link_native(
    request: &Request<'_>,
    directory: &Path,
) -> BuildResult<(
    scoop_linker::ProgramLinkOutput,
    Option<PathBuf>,
    Vec<PathBuf>,
)> {
    let target = request.target.production().map_err(|error| {
        BuildFailure::tool(
            scoop_source::DiagnosticCode::E2303,
            BuildFailurePhase::FinalLink,
            error,
        )
    })?;
    let (runtime, runtime_index, runtime_paths) = runtime_input(
        request.runtime,
        target,
        request.cache,
        request.options,
        request.vendor_root,
        request.enable_gc_stress,
        request.enable_startup_stats,
        request.profile == crate::BuildProfile::Profiling,
    )?;
    let closure =
        read_built_program(request.graph.closure(), target).map_err(BuildFailure::link)?;
    let profile = scoop_linker::resolve_program_link_profile(&closure, target, request.options)
        .map_err(BuildFailure::link)?;
    let linked = scoop_linker::link_program(
        &closure,
        &runtime,
        &profile,
        scoop_linker::ProgramLinkOptions {
            native_outputs: &request.native_outputs,
            function_order: request.function_order,
            keep_symbols: request.keep_symbols(),
            emit_debug_file: request.emit_debug_file(),
            enable_stack_trace: request.enable_stack_trace(),
        },
        request.libraries,
        &directory.join(
            if request.emit_debug_file()
                || request.options.output_kind == scoop_toolchain::FinalOutputKind::SharedLibrary
            {
                request.output.file_name().ok_or_else(|| {
                    failure(
                        scoop_source::DiagnosticCode::E2020,
                        "executable has no basename",
                    )
                })?
            } else if scoop_target_data::definition(request.target.id())
                .expect("resolved build target")
                .os
                == scoop_target_data::TargetOs::Windows
            {
                std::ffi::OsStr::new("program.exe")
            } else {
                std::ffi::OsStr::new("program")
            },
        ),
        request.cache,
    )
    .map_err(BuildFailure::link)?;
    Ok((linked, Some(runtime_index), runtime_paths))
}
