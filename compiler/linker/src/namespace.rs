//! Platform-native symbol namespaces; ELF does not use Mach-O load ordinals.
use std::collections::BTreeMap;
use std::path::PathBuf;

use scoop_lir::NativeObjectFormat;
use scoop_toolchain::{SystemExportKind, ValidatedFinalLinkProfile};
use scoop_wire::Encoder;

use crate::dynamic::{DynamicBinding, DynamicInputs, ExportStorage};
use crate::native_input::{NativeInputId, NativeInputs};
use crate::{LinkError, NativeSymbolDefinition, NativeSymbolKind, error};

pub(crate) mod coff;
pub(crate) mod elf;
pub(crate) use elf::ElfNamespace;

pub(crate) struct DarwinNamespace {
    pub providers: DynamicInputs,
    pub bindings: BTreeMap<String, DynamicBinding>,
}

pub(crate) enum NativeNamespace {
    System(std::collections::BTreeSet<String>, Vec<PathBuf>),
    Darwin(DarwinNamespace),
    Elf(Box<ElfNamespace>),
    Coff(coff::CoffNamespace),
}

pub(crate) enum NativeBinding {
    System,
    Darwin(DynamicBinding),
    Elf(elf::ElfBinding),
    Coff(coff::CoffBinding),
}

impl NativeBinding {
    pub fn symbol_binding(&self) -> crate::NativeSymbolBinding {
        match self {
            Self::Darwin(binding) => crate::NativeSymbolBinding::from_weak(binding.interface.weak),
            Self::Elf(binding) => binding.definition().binding,
            Self::Coff(
                coff::CoffBinding::Import { definition, .. }
                | coff::CoffBinding::LongImport { definition, .. },
            ) => definition.binding,
            Self::System | Self::Coff(coff::CoffBinding::Linker) => {
                crate::NativeSymbolBinding::Weak
            }
        }
    }

    pub fn definition(&self) -> Option<NativeSymbolDefinition> {
        match self {
            Self::Darwin(binding) => match binding.storage {
                ExportStorage::Definition(definition) => Some(definition),
                ExportStorage::InterfaceOnly => None,
            },
            Self::Elf(binding) => Some(binding.definition()),
            Self::Coff(
                coff::CoffBinding::Import { definition, .. }
                | coff::CoffBinding::LongImport { definition, .. },
            ) => Some(*definition),
            Self::System | Self::Coff(coff::CoffBinding::Linker) => None,
        }
    }

    pub fn is_tls(&self) -> Option<bool> {
        match self {
            Self::Darwin(binding) => Some(binding.interface.kind == SystemExportKind::ThreadLocal),
            Self::Elf(binding) => Some(binding.definition().kind == NativeSymbolKind::ThreadLocal),
            Self::Coff(
                coff::CoffBinding::Import { definition, .. }
                | coff::CoffBinding::LongImport { definition, .. },
            ) => Some(definition.kind == NativeSymbolKind::ThreadLocal),
            Self::System | Self::Coff(coff::CoffBinding::Linker) => None,
        }
    }
}

impl NativeNamespace {
    pub fn extend(
        &mut self,
        native: &mut NativeInputs,
        roots: &[PathBuf],
        profile: &ValidatedFinalLinkProfile,
    ) -> Result<(), LinkError> {
        match self {
            Self::Darwin(namespace) => namespace.providers.extend(native, roots, profile),
            Self::Elf(_) | Self::System(..) | Self::Coff(_) => Ok(()),
        }
    }

    pub fn read(
        native: &mut NativeInputs,
        roots: &[PathBuf],
        profile: &ValidatedFinalLinkProfile,
    ) -> Result<Self, LinkError> {
        match profile.target().native_object_format() {
            NativeObjectFormat::MachO64 => Ok(Self::Darwin(DarwinNamespace {
                providers: DynamicInputs::read(native, roots, profile)?,
                bindings: BTreeMap::new(),
            })),
            NativeObjectFormat::Wasm | NativeObjectFormat::Elf32 => {
                let paths = match profile {
                    ValidatedFinalLinkProfile::Wasi(wasi) => std::iter::once(wasi.crt().to_owned())
                        .chain(wasi.libraries().iter().cloned())
                        .collect(),
                    _ => profile
                        .elf_inputs()
                        .expect("ELF link")
                        .system_paths
                        .to_vec(),
                };
                Ok(Self::System(Default::default(), paths))
            }
            NativeObjectFormat::Elf64 => ElfNamespace::read(native, roots, profile)
                .map(Box::new)
                .map(Self::Elf),
            NativeObjectFormat::Coff64 => Ok(Self::Coff(coff::CoffNamespace::default())),
        }
    }

    pub fn darwin(&self) -> Result<&DarwinNamespace, LinkError> {
        match self {
            Self::Darwin(namespace) => Ok(namespace),
            Self::System(..) | Self::Elf(_) | Self::Coff(_) => Err(error(
                scoop_source::DiagnosticCode::ICE2201,
                "Mach-O operation requires a Darwin namespace",
            )),
        }
    }

    pub fn candidates(
        &self,
        native: &NativeInputs,
        symbol: &str,
        explicit: Option<&[NativeInputId]>,
        system_alias: bool,
    ) -> Result<Vec<NativeBinding>, LinkError> {
        match self {
            Self::Darwin(namespace) => namespace
                .providers
                .candidates(native, symbol, explicit)
                .map(|values| values.into_iter().map(NativeBinding::Darwin).collect()),
            Self::System(..) => Ok(vec![]),
            Self::Elf(namespace) => Ok(namespace.candidates(symbol, explicit, system_alias)),
            Self::Coff(namespace) => Ok(namespace.candidates(native, symbol, explicit)),
        }
    }

    pub fn bind(
        &mut self,
        symbol: String,
        binding: NativeBinding,
    ) -> Result<Vec<String>, LinkError> {
        let mut requirements = Vec::new();
        match (self, binding) {
            (Self::Darwin(namespace), NativeBinding::Darwin(binding)) => {
                namespace.bindings.insert(symbol, binding);
            }
            (Self::System(names, _), NativeBinding::System) => {
                names.insert(symbol);
            }
            (Self::Elf(namespace), NativeBinding::Elf(binding)) => {
                requirements = namespace.import_requirements(&binding);
                namespace.bindings.insert(symbol, binding);
            }
            (Self::Coff(namespace), NativeBinding::Coff(binding)) => {
                namespace.bindings.insert(symbol, binding);
            }
            _ => {
                return Err(error(
                    scoop_source::DiagnosticCode::ICE2201,
                    "native binding and namespace use different object formats",
                ));
            }
        }
        Ok(requirements)
    }

    pub fn bound_symbols(&self) -> Vec<&String> {
        match self {
            Self::Darwin(namespace) => namespace.bindings.keys().collect(),
            Self::System(names, _) => names.iter().collect(),
            Self::Elf(namespace) => namespace.bindings.keys().collect(),
            Self::Coff(namespace) => namespace.bindings.keys().collect(),
        }
    }

    pub fn unbind(&mut self, symbol: &str) {
        match self {
            Self::Darwin(namespace) => {
                namespace.bindings.remove(symbol);
            }
            Self::System(names, _) => {
                names.remove(symbol);
            }
            Self::Elf(namespace) => {
                namespace.bindings.remove(symbol);
            }
            Self::Coff(namespace) => {
                namespace.bindings.remove(symbol);
            }
        }
    }

    pub fn project(
        &mut self,
        definitions: &BTreeMap<String, crate::program::DefinitionOwner>,
        roots: &[PathBuf],
        profile: &ValidatedFinalLinkProfile,
    ) -> Result<(), LinkError> {
        match self {
            Self::Darwin(namespace) => {
                namespace
                    .providers
                    .project(&namespace.bindings, roots, profile)
            }
            Self::Elf(namespace) => namespace.project(definitions),
            Self::System(..) | Self::Coff(_) => Ok(()),
        }
    }

    pub fn input_paths(&self) -> Vec<PathBuf> {
        match self {
            Self::Darwin(namespace) => namespace
                .providers
                .providers
                .values()
                .map(|p| p.locator.clone())
                .collect(),
            Self::System(_, paths) => paths.clone(),
            Self::Elf(namespace) => namespace.paths.clone(),
            Self::Coff(_) => Vec::new(),
        }
    }

    pub fn encode(&self, e: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        match self {
            Self::Darwin(namespace) => namespace.providers.encode(&namespace.bindings, e),
            Self::System(names, _) => {
                e.array(names.len() as u64)?;
                for name in names {
                    e.text(name)?;
                }
                Ok(())
            }
            Self::Elf(namespace) => namespace.encode(e),
            Self::Coff(namespace) => namespace.encode(e),
        }
    }

    pub fn dump(&self) -> String {
        match self {
            Self::Darwin(namespace) => namespace.providers.dump(&namespace.bindings),
            Self::System(names, _) => format!("system linker references={}\n", names.len()),
            Self::Elf(namespace) => namespace.dump(),
            Self::Coff(namespace) => namespace.dump(),
        }
    }
}
