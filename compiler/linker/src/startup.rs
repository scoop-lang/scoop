use scoop_process::CommandExt;
use std::collections::BTreeSet;
use std::path::Path;

use scoop_toolchain::ValidatedFinalLinkProfile;

use crate::{LinkError, NativeObjectInfo, NativeSymbolKind, error, program::ProgramInputs};

mod images;
mod modules;
pub(crate) use modules::ModuleImages;

pub(crate) struct StartupObject {
    pub source: String,
    pub bytes: Vec<u8>,
    pub references: BTreeSet<String>,
}

fn startup_section(target: scoop_lir::LirTargetProfile) -> &'static str {
    match target.native_object_format() {
        scoop_lir::NativeObjectFormat::MachO64 => "__DATA_CONST,__const",
        scoop_lir::NativeObjectFormat::Wasm
        | scoop_lir::NativeObjectFormat::Elf32
        | scoop_lir::NativeObjectFormat::Elf64 => ".data.rel.ro.scoop.startup",
        scoop_lir::NativeObjectFormat::Coff64 => ".rdata$scoop_startup",
    }
}

fn compile_source(
    source: &str,
    profile: &ValidatedFinalLinkProfile,
    directory: &Path,
    stem: &str,
) -> Result<std::path::PathBuf, LinkError> {
    let source_path = directory.join(format!("{stem}.c"));
    let object = directory.join(format!("{stem}-compiled.o"));
    std::fs::write(&source_path, source)
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
    let output = profile
        .startup_toolchain()
        .object_compilation_command(&source_path, &object)
        .scoop_output()
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2202, cause))?;
    if !output.status.success() {
        return Err(error(
            scoop_source::DiagnosticCode::E2203,
            format!(
                "startup C compilation failed: {}",
                String::from_utf8_lossy(&output.stderr)
            ),
        ));
    }
    Ok(object)
}

impl StartupObject {
    pub fn build(
        inputs: &ProgramInputs<'_>,
        modules: Option<&ModuleImages>,
        profile: &ValidatedFinalLinkProfile,
        enable_stack_trace: bool,
        directory: &Path,
    ) -> Result<Self, LinkError> {
        let mut source = String::from("#include <stddef.h>\n#include <stdint.h>\n");
        source.push_str(images::TYPES);
        let section = startup_section(profile.target());
        if let Some(modules) = modules {
            let references = modules.declare(&mut source);
            return Self::build_source(
                source,
                modules.count(),
                &inputs.root,
                references,
                BTreeSet::new(),
                profile,
                enable_stack_trace,
                directory,
            );
        }
        images::emit(&mut source, &inputs.final_images, section, false);
        let mut references = inputs
            .final_images
            .iter()
            .flat_map(|image| image.references().cloned())
            .collect::<BTreeSet<_>>();
        let mut definitions = inputs
            .final_images
            .iter()
            .flat_map(|image| {
                std::iter::once(image.name.clone())
                    .chain(image.traps.iter().map(|(name, _)| name.clone()))
            })
            .collect::<BTreeSet<_>>();
        if matches!(profile, ValidatedFinalLinkProfile::Wasi(_)) {
            // wasm-ld has no ELF --defsym. Bind the String descriptor with
            // a data relocation in the generated startup object.
            source.push_str(&format!("extern const uint8_t string_descriptor[] __asm__(\"{}\");\nconst void *const scoop_td_String=string_descriptor;\n",inputs.string_target));
            definitions.insert("scoop_td_String".into());
            references.insert(inputs.string_target.clone());
        }
        Self::build_source(
            source,
            inputs.images.len(),
            &inputs.root,
            references,
            definitions,
            profile,
            enable_stack_trace,
            directory,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn build_source(
        mut source: String,
        image_count: usize,
        root: &crate::program::ProgramEntry,
        mut references: BTreeSet<String>,
        mut definitions: BTreeSet<String>,
        profile: &ValidatedFinalLinkProfile,
        enable_stack_trace: bool,
        directory: &Path,
    ) -> Result<Self, LinkError> {
        let shared = profile.output_kind() == scoop_toolchain::FinalOutputKind::SharedLibrary;
        let descriptor = if shared {
            "ScoopNativeAppEntryDescriptorV1"
        } else {
            "ScoopRootEntryDescriptorV1"
        };
        let library = matches!(root, crate::program::ProgramEntry::Library);
        if let crate::program::ProgramEntry::Managed(symbol) = root {
            references.insert(symbol.clone());
            source.push_str(&format!("extern const {descriptor} root_entry __asm__(\"{root}\") __attribute__((visibility(\"hidden\")));\n"));
        }
        let section = startup_section(profile.target());
        let windows = matches!(profile, ValidatedFinalLinkProfile::Windows(_));
        let (entry, runtime, argument_type) = if library {
            ("scoop_library_init", "scoop_rt_init_library", "void")
        } else if shared {
            ("scoop_app_init", "scoop_rt_init_native_app", "void")
        } else if windows {
            ("wmain", "scoop_rt_run_program_utf16", "uint16_t")
        } else {
            ("main", "scoop_rt_run_program", "char")
        };
        if library {
            source.push_str("extern int32_t scoop_rt_init_library(const ScoopImageDescriptorV1 *const *, uint64_t, uint32_t);\n");
        } else if shared {
            source.push_str(&format!("extern int32_t {runtime}(const ScoopImageDescriptorV1 *const *, uint64_t, const {descriptor} *, const void *, void *, ScoopAppError *, uint32_t);\n"));
        } else {
            source.push_str(&format!("extern int {runtime}(const ScoopImageDescriptorV1 *const *, uint64_t, const {descriptor} *, int32_t, const {argument_type} *const *, uint32_t);\n"));
        }
        source.push_str(&format!("\n__attribute__((used, section(\"{section}\")))\nstatic const ScoopImageDescriptorV1 *const scoop_program_images[] = {{\n"));
        for index in 0..image_count {
            source.push_str(&format!("    &image_{index},\n"));
        }
        source.push_str("};\n\n");
        if library {
            definitions.insert(
                profile
                    .target()
                    .contract()
                    .native_symbol_normalization()
                    .compiler_generated_object_symbol("scoop_module_v1"),
            );
            let (binding_type, binding) = if windows {
                // A PE import thunk is local to its caller. Keep the loader's
                // slot so the registry can compare the actual function address.
                source.push_str("extern int32_t (*__imp_scoop_rt_init_library)(const ScoopImageDescriptorV1 *const *, uint64_t, uint32_t);\n");
                references.insert("__imp_scoop_rt_init_library".to_string());
                ("**binding", "&__imp_scoop_rt_init_library")
            } else {
                ("*binding", "&scoop_rt_init_library")
            };
            source.push_str(&format!(
                r#"
__attribute__((used, visibility("default")))
const struct {{
    uint32_t version, metadata, runtime, trace;
    int32_t ({binding_type})(const ScoopImageDescriptorV1 *const *, uint64_t, uint32_t);
    const ScoopImageDescriptorV1 *const *images;
    uint64_t count;
    const ScoopExportV1 *exports;
}} scoop_module_v1 = {{1, {}, {}, {}, {binding}, scoop_program_images, {image_count}, module_exports}};
"#,
                scoop_lir::RUNTIME_METADATA_ABI_VERSION_V1,
                scoop_lir::RUNTIME_ABI_VERSION,
                u32::from(enable_stack_trace)
            ));
            source.push_str(&format!("__attribute__((visibility(\"default\"))) int32_t {entry}(void) {{ return {runtime}(scoop_program_images, {image_count}, {}); }}\n", u32::from(enable_stack_trace)));
        } else if shared {
            source.push_str(&format!("__attribute__((visibility(\"default\"))) int32_t {entry}(const void *host_api, void *out_app_api, ScoopAppError *out_error) {{\n    return {runtime}(scoop_program_images, sizeof(scoop_program_images) / sizeof(scoop_program_images[0]), &root_entry, host_api, out_app_api, out_error, {});\n}}\n", u32::from(enable_stack_trace)));
        } else {
            source.push_str(&format!("int {entry}(int argc, {argument_type} **argv) {{\n    return {runtime}(scoop_program_images, sizeof(scoop_program_images) / sizeof(scoop_program_images[0]), &root_entry, argc, (const {argument_type} *const *)argv, {});\n}}\n", u32::from(enable_stack_trace)));
        }
        let object = compile_source(&source, profile, directory, "startup")?;
        let bytes = std::fs::read(object)
            .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
        let mut info =
            NativeObjectInfo::read_with_toolchain(&bytes, profile.startup_toolchain().profile())?;
        let got = "_GLOBAL_OFFSET_TABLE_";
        if profile
            .elf_inputs()
            .is_some_and(|elf| elf.linker_defined_symbols.contains(&got))
        {
            // GNU as may retain this implicit linker symbol without a use.
            info.requirements.remove(got);
        }
        let normalization = profile.target().contract().native_symbol_normalization();
        let main = normalization.compiler_generated_object_symbol(
            if matches!(profile, ValidatedFinalLinkProfile::Wasi(_)) {
                "__main_argc_argv"
            } else {
                entry
            },
        );
        references.extend([normalization.compiler_generated_object_symbol(runtime)]);
        // On WASIp3 the backend reads and restores the task context through
        // libcalls instead of mutable Wasm globals, even in generated C.
        if profile.target() == scoop_target_data::WASM32_WASIP3 {
            for helper in [
                "__wasm_get_stack_pointer",
                "__wasm_set_stack_pointer",
                "__wasm_get_tls_base",
                "__wasm_set_tls_base",
            ] {
                if info.requirements.contains(helper) {
                    references.insert(helper.to_owned());
                }
            }
        }
        if info.requirements != references
            || info.definitions.len() != 1 + definitions.len()
            || definitions.iter().any(|name| {
                !info.definitions.get(name).is_some_and(|definition| {
                    definition.kind == NativeSymbolKind::Data
                        && definition.binding == crate::NativeSymbolBinding::Strong
                })
            })
            || !info.definitions.get(&main).is_some_and(|definition| {
                definition.kind == NativeSymbolKind::Function
                    && definition.binding == crate::NativeSymbolBinding::Strong
            })
        {
            return Err(error(
                scoop_source::DiagnosticCode::ICE2302,
                "startup object definitions or image/root/runtime references differ from its plan",
            ));
        }
        Ok(Self {
            source,
            bytes,
            references: info.requirements,
        })
    }
}

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod tests;
