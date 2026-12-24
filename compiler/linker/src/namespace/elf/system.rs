use super::*;
use crate::native_input::NativeFileKind;
use object::read::archive::ArchiveFile;
use object::{ObjectKind, ObjectSection, ObjectSymbol, SectionFlags};

impl ElfNamespace {
    pub(super) fn read_system(
        &mut self,
        profile: &ValidatedFinalLinkProfile,
        compatibility_providers: &[&str],
    ) -> Result<(), LinkError> {
        let architecture = scoop_slib::ElfArchitecture::for_target(profile.id())
            .map_err(|cause| error(scoop_source::DiagnosticCode::E2301, cause))?;
        for path in &self.paths {
            let filename = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            // Android supplies atexit and pthread_atfork in the selected CRT
            // object. They bind inside the output, not through a system DSO.
            let crt =
                profile.id() == scoop_target_data::ANDROID_AARCH64.id() && filename.ends_with(".o");
            if !crt && !filename.ends_with(".a") && !filename.contains(".so") {
                continue;
            }
            let bytes = std::fs::read(path)
                .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
            let mut symbols = BTreeMap::new();
            let (kind, name, interface) = if crt {
                symbols = exports(&bytes, architecture)?;
                (NativeFileKind::Object, filename.to_owned(), None)
            } else if bytes.starts_with(b"!<arch>\n") {
                let archive = ArchiveFile::parse(bytes.as_slice())
                    .map_err(|cause| error(scoop_source::DiagnosticCode::E2305, cause))?;
                for member in archive.members() {
                    let member = member
                        .map_err(|cause| error(scoop_source::DiagnosticCode::E2305, cause))?;
                    symbols.extend(exports(
                        member
                            .data(bytes.as_slice())
                            .map_err(|cause| error(scoop_source::DiagnosticCode::E2305, cause))?,
                        architecture,
                    )?);
                }
                (NativeFileKind::Archive, filename.to_owned(), None)
            } else if bytes.starts_with(b"\x7fELF") {
                let interface = ElfDynamic::read(&bytes, profile.id())?;
                let name = interface.soname.as_deref().unwrap_or(filename).to_owned();
                for (symbol, exports) in &interface.symbols.exports {
                    if let Some(export) = exports.iter().find(|export| export.default) {
                        symbols.insert(symbol.clone(), export.definition);
                    }
                }
                // Use the target's actual runtime directories, not archive,
                // linker script or compiler search paths.
                let path = path
                    .canonicalize()
                    .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
                if let Some(parent) = path.parent() {
                    self.system_dirs.insert(parent.to_owned());
                }
                (NativeFileKind::SharedObject, name, Some(interface.symbols))
            } else {
                // Development .so scripts name concrete ELF files in the same
                // driver trace; read those files for their exported symbols.
                continue;
            };
            let id = NativeInputId::from_bytes(&bytes, kind, profile)?;
            if compatibility_providers.contains(&name.as_str()) {
                self.compatibility_inputs.insert(id);
            }
            if let Some(exports) = interface {
                if let Some(previous) = self.system_libraries.get(&name) {
                    if previous.bytes != bytes {
                        return Err(error(
                            scoop_source::DiagnosticCode::E2306,
                            format!("conflicting ELF system providers for SONAME {name}"),
                        ));
                    }
                } else {
                    self.system_libraries.insert(
                        name,
                        ElfSystemLibrary {
                            symbols: exports,
                            bytes,
                        },
                    );
                }
            }
            self.system.extend(symbols.clone());
            self.system_inputs.insert(id, symbols);
        }
        Ok(())
    }
}

fn exports(
    bytes: &[u8],
    architecture: scoop_slib::ElfArchitecture,
) -> Result<BTreeMap<String, NativeSymbolDefinition>, LinkError> {
    let file: ElfFile64<'_> = ElfFile64::parse(bytes)
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2305, cause))?;
    if file.architecture() != architecture.object_architecture()
        || !file.is_little_endian()
        || file.kind() != ObjectKind::Relocatable
    {
        return Err(error(
            scoop_source::DiagnosticCode::E2305,
            "selected system input is not an ELF64 object for the selected target machine",
        ));
    }
    let symbols = file.symbols();
    let mut result = BTreeMap::new();
    for symbol in symbols {
        if !symbol.is_global() || symbol.is_undefined() {
            continue;
        }
        let raw = symbol.elf_symbol();
        let kind = match raw.st_type() {
            elf::STT_FUNC | elf::STT_GNU_IFUNC => NativeSymbolKind::Function,
            elf::STT_OBJECT | elf::STT_COMMON => NativeSymbolKind::Data,
            elf::STT_TLS => NativeSymbolKind::ThreadLocal,
            // Absolute version-node symbols are not addressable C definitions.
            _ => continue,
        };
        let read_only = match symbol.section_index() {
            Some(index) => match file
                .section_by_index(index)
                .map_err(|cause| error(scoop_source::DiagnosticCode::E2305, cause))?
                .flags()
            {
                SectionFlags::Elf { sh_flags } => sh_flags & u64::from(elf::SHF_WRITE) == 0,
                _ => {
                    return Err(error(
                        scoop_source::DiagnosticCode::E2305,
                        "non-ELF section in ELF input",
                    ));
                }
            },
            None => false,
        };
        result.insert(
            symbol
                .name()
                .map_err(|cause| error(scoop_source::DiagnosticCode::E2305, cause))?
                .to_owned(),
            NativeSymbolDefinition {
                kind,
                read_only,
                binding: crate::NativeSymbolBinding::from_weak(symbol.is_weak()),
            },
        );
    }
    Ok(result)
}
