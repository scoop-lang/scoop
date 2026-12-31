//! The registration table lives in the DSO that owns its definitions.
//! Its artifact-qualified name makes the native loader bind every consumer
//! to the exact shared contract used to compile it.
use super::*;
use crate::program::SelectedMembers;
use crate::program::image::SelectedImage;
use scoop_identity::ConeIdentity;
use scoop_slib::{ConeKind, ProgramLinkClosure};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::PathBuf;

pub(crate) struct ModuleGroup {
    pub owner: ConeIdentity,
    pub cones: BTreeSet<ConeIdentity>,
    pub selected: SelectedMembers,
    pub imports: BTreeSet<usize>,
    pub(crate) images: Vec<SelectedImage>,
    pub(crate) exports: Vec<(String, String)>,
}

pub(crate) struct ModuleImages {
    pub groups: Vec<ModuleGroup>,
    names: Vec<String>,
}

impl ModuleImages {
    pub fn count(&self) -> usize {
        self.names.len()
    }

    pub fn new(
        closure: &ProgramLinkClosure,
        inputs: &ProgramInputs<'_>,
        profile: &ValidatedFinalLinkProfile,
    ) -> Result<Option<Self>, LinkError> {
        if !inputs.selected.shared_runtime {
            return Ok(None);
        }
        let artifacts: BTreeMap<_, _> = closure
            .artifacts()
            .map(|(a, _)| (a.identity(), a))
            .collect();
        let mut positions = BTreeMap::new();
        let mut groups = Vec::new();
        let mut names = Vec::new();
        let native: Vec<_> = inputs
            .native
            .files
            .values()
            .flat_map(|file| file.objects())
            .flat_map(|(_, info, _, _)| info.requirements.iter().map(String::as_str))
            .collect();
        for (root, _) in closure.artifacts() {
            let owner = root.identity();
            if owner != ConeIdentity::CORE
                && owner != closure.root()
                && root.manifest().cone().kind() != ConeKind::DynamicLibrary
            {
                continue;
            }
            // Stop at an import. Its static dependencies belong to that provider,
            // even when the current module also depends on the same artifact.
            let mut cones = BTreeSet::new();
            let mut imports = BTreeSet::new();
            let mut pending = vec![owner];
            while let Some(id) = pending.pop() {
                if let Some(&index) = positions.get(&id) {
                    imports.insert(index);
                } else if cones.insert(id) {
                    pending.extend(
                        artifacts[&id]
                            .manifest()
                            .direct_dependencies()
                            .iter()
                            .map(|d| d.identity()),
                    );
                }
            }
            if owner != ConeIdentity::CORE {
                imports.insert(0);
            }
            positions.insert(owner, groups.len());
            let mut included = cones.clone();
            included.insert(ConeIdentity::CORE);
            let selected = SelectedMembers::for_module(closure, &included, native.iter().copied())?;
            let mut images = Vec::new();
            let mut local = BTreeMap::new();
            for &id in &cones {
                if id != owner {
                    local.insert(
                        *id.as_array(),
                        crate::program::image::instance(owner, id.as_array()),
                    );
                }
            }
            for (artifact, _) in closure.artifacts() {
                let cone = artifact.identity();
                if !cones.contains(&cone) {
                    continue;
                }
                let mut image = SelectedImage::new(artifact, selected.definitions(cone), profile);
                write!(
                    image.name,
                    "${}",
                    artifact.manifest().artifact_fingerprint()
                )
                .unwrap();
                if cone != owner {
                    image.private = true;
                    image.cone = local[&image.cone];
                    write!(image.name, "${owner}").unwrap();
                }
                for dep in &mut image.dependencies {
                    if let Some(&scoped) = local.get(dep) {
                        *dep = scoped;
                    }
                }
                names.push(image.name.clone());
                images.push(image);
            }
            groups.push(ModuleGroup {
                owner,
                cones,
                selected,
                imports,
                images,
                exports: Vec::new(),
            });
        }
        let prefix = inputs.symbol("scoop_bind_");
        for (id, owner) in inputs.native.embedded_owners() {
            let Some(&index) = positions.get(&owner) else {
                continue;
            };
            if artifacts[&owner].manifest().cone().kind() != ConeKind::DynamicLibrary {
                continue;
            }
            for (_, info, _, _) in inputs.native.files[&id].objects() {
                for symbol in info.definitions.keys() {
                    if let Some(name) = symbol.strip_prefix(&prefix) {
                        groups[index]
                            .exports
                            .push((name.to_owned(), inputs.symbol(name)));
                    }
                }
            }
        }
        Ok(Some(Self { groups, names }))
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
        let exports = &self.groups.last().expect("root image").exports;
        for (index, (name, symbol)) in exports.iter().enumerate() {
            // A named static array keeps the bytes internal even on MSVC,
            // where a plain string literal can become a global COMDAT.
            writeln!(
                source,
                "static const char export_name_{index}[] = \"{name}\";"
            )
            .unwrap();
            writeln!(
                source,
                "extern void export_{index}(void) __asm__(\"{symbol}\");"
            )
            .unwrap();
            references.insert(symbol.clone());
        }
        source.push_str("static const ScoopExportV1 module_exports[] = {\n");
        for index in 0..exports.len() {
            writeln!(
                source,
                "    {{export_name_{index}, (void *)&export_{index}}},"
            )
            .unwrap();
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
            &self.groups[index].images,
            startup_section(profile.target()),
            true,
        );
        if index != 0 && matches!(profile, ValidatedFinalLinkProfile::Windows(w) if w.microsoft()) {
            source.push_str(include_str!("pe_imports.c"));
        }
        compile_source(&source, profile, directory, &format!("images-{index}"))
    }
}
