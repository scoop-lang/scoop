//! The registration table lives in the DSO that owns its definitions.
//! Its artifact-qualified name makes the native loader bind every consumer
//! to the exact shared contract used to compile it.
use super::*;
use crate::program::image::SelectedImage;
use scoop_identity::ConeIdentity;
use scoop_slib::{ConeKind, ProgramLinkClosure};
use std::fmt::Write;
use std::path::PathBuf;

pub(crate) struct ModuleImages {
    groups: Vec<Vec<SelectedImage>>,
    names: Vec<String>,
    exports: Vec<(String, String)>,
}

impl ModuleImages {
    pub fn new(closure: &ProgramLinkClosure, inputs: &ProgramInputs<'_>) -> Option<Self> {
        if !inputs.selected.shared_runtime {
            return None;
        }
        let mut groups = vec![Vec::new()];
        let mut root = Vec::new();
        let mut names = Vec::new();
        for ((artifact, _), image) in closure.artifacts().zip(&inputs.final_images) {
            let mut image = image.clone();
            image.name.push('$');
            for byte in artifact.manifest().artifact_fingerprint().as_array() {
                write!(image.name, "{byte:02x}").unwrap();
            }
            names.push(image.name.clone());
            if artifact.identity() == ConeIdentity::CORE {
                groups[0].push(image);
            } else if artifact.identity() != closure.root()
                && artifact.manifest().cone().kind() == ConeKind::DynamicLibrary
            {
                groups.push(vec![image]);
            } else {
                root.push(image);
            }
        }
        groups.push(root);
        let prefix = inputs.symbol("scoop_bind_");
        let mut exports = Vec::new();
        if closure.root_kind() == ConeKind::DynamicLibrary {
            for (id, owner) in inputs.native.embedded_owners() {
                if owner != closure.root() {
                    continue;
                }
                for (_, info, _, _) in inputs.native.files[&id].objects() {
                    for symbol in info.definitions.keys() {
                        if let Some(name) = symbol.strip_prefix(&prefix) {
                            exports.push((name.to_owned(), inputs.symbol(name)));
                        }
                    }
                }
            }
        }
        Some(Self {
            groups,
            names,
            exports,
        })
    }

    pub(super) fn declare(&self, source: &mut String) -> BTreeSet<String> {
        for (i, name) in self.names.iter().enumerate() {
            writeln!(
                source,
                "extern const ScoopImageDescriptorV1 image_{i} __asm__(\"{name}\");"
            )
            .unwrap();
        }
        let mut references: BTreeSet<_> = self.names.iter().cloned().collect();
        source.push_str("typedef struct { const char *name; void *address; } ScoopExportV1;\n");
        for (index, (_, symbol)) in self.exports.iter().enumerate() {
            writeln!(
                source,
                "extern void export_{index}(void) __asm__(\"{symbol}\");"
            )
            .unwrap();
            references.insert(symbol.clone());
        }
        source.push_str("static const ScoopExportV1 module_exports[] = {\n");
        for (index, (name, _)) in self.exports.iter().enumerate() {
            writeln!(source, "    {{\"{name}\", (void *)&export_{index}}},").unwrap();
        }
        source.push_str("    {0, 0}\n};\n");
        references
    }

    pub fn compile(
        &self,
        index: usize,
        profile: &ValidatedFinalLinkProfile,
        directory: &Path,
    ) -> Result<PathBuf, LinkError> {
        let mut source = String::from("#include <stdint.h>\n#include <stddef.h>\n");
        source.push_str(images::TYPES);
        images::emit(
            &mut source,
            &self.groups[index],
            startup_section(profile.target()),
            true,
        );
        compile_source(&source, profile, directory, &format!("images-{index}"))
    }
}
