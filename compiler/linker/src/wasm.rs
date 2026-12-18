//! Link a Wasm program without loading a C toolchain, native images or a runtime.
use super::{LinkError, ProgramLinkOutput, ResolvedLinkPlanFingerprint, error};
use scoop_source::DiagnosticCode;
use std::{io::Write, path::Path};

pub fn check_wasm_link_options(
    compiler: &scoop_toolchain::CToolchainOptions,
    link: &scoop_toolchain::FinalLinkOptions,
    runtime_index: Option<&Path>,
    gc_stress: bool,
    startup_stats: bool,
    library_paths: &[std::path::PathBuf],
) -> Result<(), LinkError> {
    if compiler.has_machine_options()
        || link.requires_native_linker()
        || runtime_index.is_some()
        || gc_stress
        || startup_stats
        || !library_paths.is_empty()
    {
        return Err(error(
            DiagnosticCode::E2001,
            "Wasm GC does not accept native runtime, link or debug options",
        ));
    }
    Ok(())
}

pub fn link_wasm(
    root: &scoop_slib::ArtifactFile,
    dependencies: &[&scoop_slib::ArtifactFile],
    target: scoop_lir::wasm::GcTarget,
    output: &Path,
) -> Result<ProgramLinkOutput, LinkError> {
    let program = scoop_slib::read_wasm_program(root, dependencies, target)
        .map_err(|e| error(e.code(), e))?;
    let assembly = scoop_codegen_wasm::assemble(&program.members, program.entry)
        .map_err(|e| error(DiagnosticCode::E2409, e))?;
    let bytes = assembly.module;
    let fingerprint =
        ResolvedLinkPlanFingerprint::from_array(*scoop_wire::sha256(&bytes).as_array());
    let mut plan_dump = format!("{} dependency order\n", target.canonical);
    for module in &program.members {
        plan_dump.push_str(&format!("{}\n", module.cone));
    }
    let publish = || -> std::io::Result<()> {
        let parent = output
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(parent)?;
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        temp.write_all(&bytes)?;
        scoop_process::check_interrupted()?;
        temp.persist(output)?;
        Ok(())
    };
    publish().map_err(|e| {
        error(
            DiagnosticCode::E2201,
            format!("cannot publish {}: {e}", output.display()),
        )
    })?;
    Ok(ProgramLinkOutput {
        path: output.to_owned(),
        fingerprint,
        plan_dump,
        debug_file: None,
        import_library: None,
        native_outputs: vec![],
        input_paths: vec![],
    })
}
