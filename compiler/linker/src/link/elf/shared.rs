use super::*;
use crate::namespace::ElfNamespace;
use crate::native_input::NativeInputs;

impl ElfNamespace {
    pub(crate) fn append_shared_inputs(
        &self,
        native: &NativeInputs,
        directory: &Path,
        command: &mut std::process::Command,
        libraries: &[NativeInputId],
        shared: bool,
    ) -> Result<(), LinkError> {
        let scratch = directory.join("shared");
        std::fs::create_dir(&scratch)
            .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
        let stage = self.resolve_indirect && !shared && !self.load_order.is_empty();
        if stage {
            // ld.bfd must see the dynamic definition even when the program
            // provides a private symbol of the same name. Allowing unresolved
            // shared-library imports disables its DT_NEEDED traversal.
            self.stage_dependencies(native, &scratch, command)?;
        } else if libraries.len() < self.load_order.len() {
            // LLD and shared objects rely on project() for transitive
            // imports. Keep --no-undefined for the image's own objects.
            command.arg("-Wl,--allow-shlib-undefined");
        }
        for symbol in &self.program_exports {
            command
                .arg("-Xlinker")
                .arg(format!("--export-dynamic-symbol={symbol}"));
        }
        command.arg("-Wl,--push-state,--no-as-needed");
        for id in libraries {
            let file = &native.files[id];
            let provider = &self.providers[id];
            if provider.interface.soname.is_some() {
                if stage {
                    command.arg(scratch.join("needed").join(self.lookup_name(*id).as_ref()));
                } else {
                    let path = scratch.join(format!("{id}.so"));
                    write_new(&path, &file.bytes[file.slice.clone()])?;
                    command.arg(path);
                }
            } else {
                // -l:filename retains a normal DT_NEEDED name for SONAME-less DSOs.
                let path = scratch.join(&provider.name);
                if stage {
                    // Keep -L isolated from the indirect lookup directory.
                    let source = scratch.join("needed").join(self.lookup_name(*id).as_ref());
                    std::fs::hard_link(&source, &path)
                        .or_else(|_| std::fs::copy(source, &path).map(|_| ()))
                        .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
                } else {
                    write_new(&path, &file.bytes[file.slice.clone()])?;
                }
                command
                    .arg("-L")
                    .arg(&scratch)
                    .arg(format!("-l:{}", provider.name));
            }
        }
        command.arg("-Wl,--pop-state");
        for path in self.rpaths(libraries) {
            command.args(["-Xlinker", "-rpath", "-Xlinker"]).arg(path);
        }
        Ok(())
    }
}
