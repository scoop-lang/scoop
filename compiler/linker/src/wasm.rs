//! One entry for GC-only modules and programs with reachable C functions.
use super::{LinkError, ProgramLinkOutput, ResolvedLinkPlanFingerprint, error};
use crate::{OutputLayout, OutputLocation};
use scoop_source::DiagnosticCode;
use std::{fs, path::Path};

mod emscripten;
mod exports;

pub const WEB_LOADER: &str = concat!(
    include_str!("../../../runtime/wasm/host.mjs"),
    "\n",
    include_str!("../../../runtime/wasm/app.mjs")
);

pub fn check_wasm_link_options(
    compiler: &scoop_toolchain::CToolchainOptions,
    link: &scoop_toolchain::FinalLinkOptions,
    runtime_index: Option<&Path>,
    gc_stress: bool,
    startup_stats: bool,
) -> Result<(), LinkError> {
    if compiler.has_machine_options()
        || link.requires_native_linker()
        || runtime_index.is_some()
        || gc_stress
        || startup_stats
    {
        return Err(error(
            DiagnosticCode::E2001,
            "Wasm GC does not accept native runtime, link or debug options",
        ));
    }
    Ok(())
}

pub struct WasmInputs<'a> {
    pub library_paths: &'a [std::path::PathBuf],
    pub outputs: &'a [scoop_toolchain::NativeLibraryOutput],
    pub resources: &'a [std::path::PathBuf],
}

pub fn link_wasm(
    root: &scoop_slib::ArtifactFile,
    dependencies: &[&scoop_slib::ArtifactFile],
    target: scoop_lir::wasm::GcTarget,
    tools: &scoop_toolchain::CToolchainOptions,
    inputs: WasmInputs<'_>,
    output: &Path,
) -> Result<ProgramLinkOutput, LinkError> {
    let WasmInputs {
        library_paths,
        outputs,
        resources,
    } = inputs;
    let program = scoop_slib::read_wasm_program(root, dependencies, target)
        .map_err(|e| error(e.code(), e))?;
    let (_, libraries) = crate::program::native::declarations::merge(
        program
            .requirements
            .iter()
            .map(|(name, surface)| (name, surface)),
    )?;
    let assembly = scoop_codegen_wasm::assemble(&program.members, program.entry)
        .map_err(|e| error(DiagnosticCode::E2409, e))?;
    let mut plan_dump = format!("{} dependency order\n", target.canonical);
    for module in &program.members {
        plan_dump.push_str(&format!("{}\n", module.cone));
    }
    let io = |e: std::io::Error| {
        error(
            DiagnosticCode::E2201,
            format!("cannot produce {}: {e}", output.display()),
        )
    };
    let destination = OutputLocation::new(output).map_err(io)?;
    let staging = tempfile::Builder::new()
        .prefix(".scoop-wasm-")
        .tempdir_in(destination.parent())
        .map_err(io)?;
    let application = staging.path().join("program");
    let mut hash = scoop_wire::CanonicalHashStream::new();
    let digest = |bytes: &[u8]| scoop_wire::sha256(bytes);
    hash.update_raw(digest(&assembly.module).as_array());
    let mut input_paths = Vec::new();
    let mut native_outputs = Vec::new();
    let layout = if assembly.c_imports.is_empty() {
        fs::write(&application, &assembly.module).map_err(io)?;
        OutputLayout::File
    } else {
        fs::create_dir(&application).map_err(io)?;
        fs::write(application.join("app.wasm"), &assembly.module).map_err(io)?;
        let cxx = program
            .requirements
            .iter()
            .any(|(_, surface)| surface.cxx());
        let driver = tools.emscripten_driver(cxx);
        native_outputs = crate::native_input::produced::select(
            &libraries,
            library_paths,
            outputs,
            &mut input_paths,
        )?;
        let mut bindings = crate::native_input::produced::Bindings::default();
        bindings.bind_outputs(&native_outputs)?;
        let mut roots = library_paths.to_vec();
        if let Some(sysroot) = &tools.sysroot {
            roots.push(scoop_toolchain::library_root(sysroot, target.canonical));
        }
        let mut link = emscripten::Link {
            bindings,
            roots: &roots,
            inputs: &mut input_paths,
            directory: &application,
            driver,
            libraries: &libraries,
            objects: &program.objects,
            imports: &assembly.c_imports,
            plan: &mut plan_dump,
        };
        link.run(cxx, assembly.table_entries.is_some())?;
        let binary = fs::read(application.join("native.wasm")).map_err(io)?;
        exports::check(&binary, &assembly.c_imports)?;
        let loader = format!(
            "{WEB_LOADER}\nconst fixedSize = {}, fixedAlignment = {}, tableEntries = {};\n",
            assembly.fixed_size,
            assembly.fixed_alignment,
            serde_json::to_string(&assembly.table_entries).expect("optional u32")
        );
        fs::write(application.join("app.mjs"), &loader).map_err(io)?;
        hash.update_raw(digest(&binary).as_array());
        hash.update_raw(digest(&fs::read(application.join("native.mjs")).map_err(io)?).as_array());
        hash.update_raw(digest(loader.as_bytes()).as_array());
        OutputLayout::WebApplication
    };
    let fingerprint = ResolvedLinkPlanFingerprint::from_array(*hash.finalize().as_array());
    plan_dump.push_str(&format!(
        "output {layout:?} {}\n",
        layout.entry(output).display()
    ));
    destination
        .publish_resources(
            &application,
            Some(fingerprint.as_array()),
            layout,
            resources,
        )
        .map_err(io)?;
    Ok(ProgramLinkOutput {
        shared_files: Vec::new(),
        layout,
        path: output.to_owned(),
        fingerprint,
        plan_dump,
        debug_file: None,
        import_library: None,
        native_outputs,
        input_paths,
    })
}

type Imports =
    std::collections::BTreeMap<String, scoop_lir::wasm::CallAbi<scoop_lir::wasm::TypeRef>>;
