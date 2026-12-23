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
    ) -> Result<(), LinkError> {
        let scratch = directory.join("shared");
        std::fs::create_dir(&scratch)
            .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
        if libraries.len() < self.load_order.len() {
            // project() already resolved all DSO imports and versions in their
            // original directories. The snapshots have a different $ORIGIN.
            // Keep --no-undefined for the program's own objects.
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
                let path = scratch.join(format!("{id}.so"));
                write_new(&path, &file.bytes[file.slice.clone()])?;
                command.arg(&path);
            } else {
                // -l:filename retains a normal DT_NEEDED name for SONAME-less DSOs.
                let path = scratch.join(&provider.name);
                write_new(&path, &file.bytes[file.slice.clone()])?;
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
