use super::*;
use crate::native_input::elf_dynamic::{ElfDynamic, ElfExport, ElfImport, ElfSymbols};
use object::read::elf::ElfFile64;
use object::{Object, elf};
use std::collections::BTreeSet;
use std::sync::Arc;

#[cfg(all(test, target_os = "linux"))]
mod dependency_tests;
mod graph;
mod plan;
mod system;
#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod tests;

#[derive(Clone)]
pub(crate) enum ElfBinding {
    System(NativeSymbolDefinition),
    Shared {
        input: NativeInputId,
        export: ElfExport,
    },
}
impl ElfBinding {
    pub fn shared_input(&self) -> Option<NativeInputId> {
        match self {
            Self::Shared { input, .. } => Some(*input),
            Self::System(_) => None,
        }
    }

    pub fn definition(&self) -> NativeSymbolDefinition {
        match self {
            Self::System(definition) => *definition,
            Self::Shared { export, .. } => export.definition,
        }
    }
}

pub(crate) struct ElfProvider {
    pub name: String,
    pub locator: PathBuf,
    pub interface: Arc<ElfDynamic>,
}

pub(crate) struct ElfDependency {
    pub name: String,
    pub provider: NativeInputId,
    needs_runpath: bool,
}

pub(crate) struct ElfSystemLibrary {
    symbols: ElfSymbols,
    pub bytes: Vec<u8>,
}

pub(crate) struct ElfNamespace {
    pub system: BTreeMap<String, NativeSymbolDefinition>,
    pub bindings: BTreeMap<String, ElfBinding>,
    pub system_libraries: BTreeMap<String, ElfSystemLibrary>,
    pub system_inputs: BTreeMap<NativeInputId, BTreeMap<String, NativeSymbolDefinition>>,
    compatibility_inputs: BTreeSet<NativeInputId>,
    pub providers: BTreeMap<NativeInputId, ElfProvider>,
    pub roots: Vec<NativeInputId>,
    pub link_inputs: Vec<NativeInputId>,
    pub load_order: Vec<NativeInputId>,
    pub program_exports: BTreeSet<String>,
    pub hidden: BTreeSet<String>,
    extra_imports: BTreeMap<NativeInputId, Vec<String>>,
    pub edges: BTreeMap<NativeInputId, Vec<ElfDependency>>,
    include_library_rpaths: bool,
    pub resolve_indirect: bool,
    pub paths: Vec<PathBuf>,
    system_dirs: BTreeSet<PathBuf>,
}

impl ElfNamespace {
    pub fn read(
        native: &mut NativeInputs,
        roots: &[PathBuf],
        profile: &ValidatedFinalLinkProfile,
    ) -> Result<Self, LinkError> {
        let elf = profile.elf_inputs().ok_or_else(|| {
            error(
                scoop_source::DiagnosticCode::ICE2201,
                "ELF namespace requires selected ELF link inputs",
            )
        })?;
        let mut result = Self {
            system: BTreeMap::new(),
            system_libraries: BTreeMap::new(),
            system_inputs: BTreeMap::new(),
            compatibility_inputs: BTreeSet::new(),
            providers: BTreeMap::new(),
            roots: Vec::new(),
            link_inputs: Vec::new(),
            load_order: Vec::new(),
            program_exports: BTreeSet::new(),
            hidden: BTreeSet::new(),
            extra_imports: BTreeMap::new(),
            edges: BTreeMap::new(),
            include_library_rpaths: elf.include_library_rpaths,
            resolve_indirect: elf.resolve_indirect,
            bindings: BTreeMap::new(),
            paths: elf.system_paths.to_vec(),
            system_dirs: BTreeSet::new(),
        };
        result.read_system(profile, elf.compatibility_providers)?;
        result.read_graph(native, roots, profile, elf.conflicting_unwind_prefixes)?;
        Ok(result)
    }

    // Visibility is combined across selected inputs, even if a stronger
    // definition in another object wins the normal symbol selection.
    pub fn include_object(&mut self, object: &crate::NativeObjectInfo) {
        self.hidden.extend(object.elf_hidden.iter().cloned());
    }

    pub fn selected_imports(&self) -> impl Iterator<Item = &ElfImport> {
        // import_requirements visits the dependency closure of each binding.
        self.extra_imports
            .keys()
            .flat_map(|id| &self.providers[id].interface.symbols.imports)
    }

    pub fn shared_library(&self, symbol: &str) -> Option<NativeInputId> {
        // An object with a private definition uses that definition even
        // when another DSO needs a public provider for the same name.
        if self.hidden.contains(symbol) {
            return None;
        }
        self.bindings.get(symbol)?.shared_input()
    }

    pub fn candidates(
        &self,
        symbol: &str,
        explicit: Option<&[NativeInputId]>,
        system_alias: bool,
    ) -> Vec<NativeBinding> {
        let mut result = Vec::new();
        for id in self
            .roots
            .iter()
            .filter(|id| explicit.is_none_or(|explicit| explicit.contains(id)))
        {
            if let Some(export) = self.providers[id].interface.symbols.find(symbol, None) {
                result.push(NativeBinding::Elf(ElfBinding::Shared {
                    input: *id,
                    export: export.clone(),
                }));
            }
        }
        let definition = match explicit {
            None => self.system.get(symbol),
            Some(ids) => ids
                .iter()
                .filter_map(|id| self.system_inputs.get(id))
                .find_map(|symbols| symbols.get(symbol)),
        }
        .or_else(|| {
            system_alias.then(|| {
                self.compatibility_inputs
                    .iter()
                    .find_map(|id| self.system_inputs[id].get(symbol))
            })?
        });
        if let Some(definition) = definition {
            result.push(NativeBinding::Elf(ElfBinding::System(*definition)));
        }
        result
    }

    pub fn system_import(&self, import: &ElfImport) -> bool {
        if let Some(library) = &import.library {
            return self.system_libraries.get(library).is_some_and(|dso| {
                dso.symbols
                    .find(&import.name, import.version.as_deref())
                    .is_some()
            });
        }
        self.system_libraries.values().any(|dso| {
            dso.symbols
                .find(&import.name, import.version.as_deref())
                .is_some()
        })
    }
}
