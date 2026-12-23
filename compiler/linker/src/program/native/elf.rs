//! Resolve the uncommon case of a native DSO importing a generated symbol.
//! Link ownership indexes identify the members without opening other objects.
use super::selection::{Candidate, choose};
use super::{DefinitionOwner, LinkError, ProgramEntry, ProgramInputs, ProgramLinkClosure, error};
use crate::namespace::{ElfNamespace, NativeBinding, NativeNamespace, elf::ElfBinding};
use object::{Object, ObjectSymbol};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn include_visibility(
    inputs: &mut ProgramInputs<'_>,
    closure: &ProgramLinkClosure,
) -> Result<(), LinkError> {
    let NativeNamespace::Elf(elf) = &mut inputs.namespace else {
        return Ok(());
    };
    let imported: BTreeSet<_> = elf
        .selected_imports()
        .filter(|import| {
            import.version.is_none()
                && matches!(
                    inputs.definitions.get(&import.name),
                    Some(DefinitionOwner::Scoop(_))
                )
        })
        .map(|import| import.name.as_bytes().to_owned())
        .collect();
    if imported.is_empty() {
        return Ok(());
    }

    // Startup emits a hidden reference to the managed entry. Its image
    // descriptors are private or renamed for the shared module group.
    if let ProgramEntry::Managed(entry) = &inputs.root {
        elf.hidden.insert(entry.clone());
    }
    for image in &inputs.final_images {
        elf.hidden.extend(image.defined_names().map(str::to_owned));
    }
    for (artifact, symbols) in closure.artifacts() {
        let definitions = symbols
            .defined_symbols()
            .owners()
            .iter()
            .map(|definition| (definition.member(), definition.symbol()));
        let references = symbols
            .requirements()
            .iter()
            .map(|reference| (reference.member(), reference.symbol()));
        let members: BTreeSet<_> = definitions
            .chain(references)
            .filter(|(member, name)| {
                imported.contains(*name) && inputs.selected.contains(artifact.identity(), *member)
            })
            .map(|(member, _)| member)
            .collect();
        for member in members {
            let bytes = artifact
                .object_bytes(member)
                .map_err(|cause| error(cause.code(), cause))?;
            let file = object::File::parse(bytes)
                .map_err(|cause| error(scoop_source::DiagnosticCode::E2305, cause))?;
            for symbol in file
                .symbols()
                .filter(|s| crate::native_object::elf_hidden(s.flags()))
            {
                let name = symbol
                    .name()
                    .map_err(|cause| error(scoop_source::DiagnosticCode::E2305, cause))?;
                if imported.contains(name.as_bytes()) {
                    elf.hidden.insert(name.to_owned());
                }
            }
        }
    }
    Ok(())
}

impl ElfNamespace {
    // The definition in the image is private, so only a public export of
    // an explicitly supplied DSO can supplement the missing binding. Leave
    // absent providers to project(), which checks the final load graph.
    pub(crate) fn supplement_private_imports(
        &mut self,
        definitions: &BTreeMap<String, DefinitionOwner>,
        supplements: &mut BTreeMap<String, ElfBinding>,
        format: scoop_lir::NativeObjectFormat,
    ) -> Result<BTreeMap<String, Vec<String>>, LinkError> {
        let mut imports = BTreeMap::new();
        for symbol in self.private_imports(definitions, supplements) {
            let candidates = self
                .candidates(&symbol, None, false)
                .into_iter()
                .filter(|binding| matches!(binding, NativeBinding::Elf(ElfBinding::Shared { .. })))
                .map(|binding| {
                    let strength = binding.symbol_binding();
                    (Candidate::Dynamic(binding), strength)
                })
                .collect();
            let Some(Candidate::Dynamic(NativeBinding::Elf(binding))) =
                choose(&symbol, candidates, format)?
            else {
                continue;
            };
            let requirements = self.import_requirements(&binding);
            if !requirements.is_empty() {
                imports.insert(symbol.clone(), requirements);
            }
            supplements.insert(symbol, binding);
        }
        Ok(imports)
    }
}
