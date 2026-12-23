use super::*;
use scoop_protocol::HostPathCarrier;
use scoop_wire::{Digest256, encode, sha256};

pub(super) fn of(request: &Request<'_>) -> BuildResult<Digest256> {
    let artifacts = request
        .graph
        .artifacts()
        .iter()
        .map(|node| {
            let summary = node.artifact().summary();
            Ok((
                encode(&summary.cone().identity())
                    .map_err(|error| failure(scoop_source::DiagnosticCode::ICE2201, error))?,
                encode(&summary.code_fingerprint_availability())
                    .map_err(|error| failure(scoop_source::DiagnosticCode::ICE2201, error))?,
            ))
        })
        .collect::<BuildResult<Vec<_>>>()?;
    let path = |path: &Path| {
        HostPathCarrier::from_path(path)
            .map_err(|error| failure(scoop_source::DiagnosticCode::ICE2201, error))
    };
    let options = request.options;
    let mode = match options.mode {
        None => "default",
        Some(scoop_toolchain::LinkMode::Static) => "static",
        Some(scoop_toolchain::LinkMode::Dynamic) => "dynamic",
    };
    let runtime = match request.runtime {
        RuntimeInput::Engine => None,
        RuntimeInput::ObjectIndex(index) => Some(("index", path(index)?)),
        RuntimeInput::SourceRoot(root) => Some(("source", path(root)?)),
    };
    let web = if request.target.native_profile().is_none() {
        let tools = request.wasm_tools()?;
        Some((
            tools.sysroot.as_deref().map(path).transpose()?,
            path(tools.emscripten_driver(false))?,
            path(tools.emscripten_driver(true))?,
            *sha256(scoop_linker::WEB_LOADER.as_bytes()).as_array(),
        ))
    } else {
        None
    };
    let configuration = (
        artifacts,
        encode(request.graph.root().artifact().summary().cone())
            .map_err(|error| failure(scoop_source::DiagnosticCode::ICE2201, error))?,
        (
            runtime,
            web,
            request.enable_gc_stress,
            request.enable_startup_stats,
        ),
        encode(&scoop_identity::TargetProfileWireId::new(
            request.target.id(),
        ))
        .map_err(|error| failure(scoop_source::DiagnosticCode::ICE2201, error))?,
        (
            request.profile.as_str(),
            request.target.apple_minimum_os().map(|v| v.packed()),
        ),
        (
            request.function_order,
            request.keep_symbols(),
            request.target.native_profile().is_some_and(|target| {
                options
                    .output_kind
                    .dead_strip(target, request.keep_symbols() || request.emit_debug_file())
            }),
        ),
        request.enable_stack_trace(),
        (
            request.emit_debug_file(),
            (request.emit_debug_file()
                || options.output_kind == scoop_toolchain::FinalOutputKind::SharedLibrary)
                .then(|| {
                    request
                        .output
                        .file_name()
                        .map(std::ffi::OsStr::as_encoded_bytes)
                }),
        ),
        (
            mode,
            options.output_kind == scoop_toolchain::FinalOutputKind::SharedLibrary,
            &options.install_name,
            &options.soname,
        ),
        options.sysroot.as_deref().map(path).transpose()?,
        options.unwind_prefix.as_deref().map(path).transpose()?,
        (
            options.swift_toolchain.as_deref().map(path).transpose()?,
            &request.companions,
            request
                .bundled
                .iter()
                .map(|(name, file)| Ok((name, path(file)?)))
                .collect::<BuildResult<Vec<_>>>()?,
            request
                .graph
                .swift_products()
                .iter()
                .map(|product| product.link_key.as_array())
                .collect::<Vec<_>>(),
        ),
        request
            .libraries
            .iter()
            .map(|p| path(p))
            .collect::<BuildResult<Vec<_>>>()?,
    );
    let bytes = serde_json::to_vec(&configuration)
        .map_err(|error| failure(scoop_source::DiagnosticCode::ICE2201, error))?;
    Ok(sha256(&bytes))
}
