//! Link a Wasm program without loading a C toolchain, native images or a runtime.
use super::{
    ArtifactLinkRequest, LinkError, ProgramLinkOutput, ResolvedLinkPlanFingerprint, error,
};
use scoop_source::DiagnosticCode;
use std::{io::Write, path::Path};

impl ArtifactLinkRequest {
    pub(crate) fn check_wasm_options(&self) -> Result<(), LinkError> {
        let c = &self.c_toolchain;
        let link = &self.final_link;
        if c.compiler.is_some()
            || c.cxx_compiler.is_some()
            || c.native_sysroot.is_some()
            || c.deployment.explicit_argument().is_some()
            || self.runtime_index.is_some()
            || self.enable_gc_stress
            || self.enable_startup_stats
            || !self.library_paths.is_empty()
            || link.unwind_prefix.is_some()
            || link.swift_toolchain.is_some()
            || link.linker.is_some()
            || link.mode.is_some()
            || link.keep_symbols
            || link.emit_debug_file
            || link.enable_stack_trace == Some(true)
            || link.soname.is_some()
            || link.install_name.is_some()
        {
            return Err(error(
                DiagnosticCode::E2001,
                "Wasm GC does not accept native runtime, link or debug options",
            ));
        }
        Ok(())
    }
}

pub fn link_wasm(
    root: &scoop_slib::ArtifactFile,
    dependencies: &[&scoop_slib::ArtifactFile],
    target: scoop_lir::wasm::GcTarget,
    output: &Path,
) -> Result<ProgramLinkOutput, LinkError> {
    let program = scoop_slib::read_wasm_program(root, dependencies, target)
        .map_err(|e| error(e.code(), e))?;
    let bytes = scoop_codegen_wasm::assemble(&program.members, program.entry)
        .map_err(|e| error(DiagnosticCode::E2409, e))?;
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
