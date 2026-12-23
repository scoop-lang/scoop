use super::*;
use object::elf;

pub(crate) fn is_hidden(
    flags: object::SymbolFlags<object::SectionIndex, object::SymbolIndex>,
) -> bool {
    matches!(flags, object::SymbolFlags::Elf { st_info, st_other }
        if matches!(st_info >> 4, elf::STB_GLOBAL | elf::STB_WEAK | elf::STB_GNU_UNIQUE)
            && matches!(st_other & 3, elf::STV_HIDDEN | elf::STV_INTERNAL))
}

pub(super) fn read(
    bytes: &[u8],
    target: scoop_lir::TargetProfileId,
) -> Result<NativeObjectInfo, LinkError> {
    let machine = scoop_slib::ElfArchitecture::for_target(target)
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2301, cause))?;
    let file = object::File::parse(bytes)
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2305, cause))?;
    if file.architecture() != machine.object_architecture()
        || file.format() != object::BinaryFormat::Elf
        || !file.is_little_endian()
        || file.kind() != ObjectKind::Relocatable
    {
        return Err(error(
            scoop_source::DiagnosticCode::E2305,
            "native input must be a little-endian ELF object for the selected target",
        ));
    }
    let mut definitions = BTreeMap::new();
    let mut requirements = BTreeSet::new();
    let mut elf_hidden = BTreeSet::new();
    for symbol in file.symbols().filter(|symbol| symbol.is_global()) {
        let name = symbol
            .name()
            .map_err(|cause| error(scoop_source::DiagnosticCode::E2305, cause))?
            .to_owned();
        if is_hidden(symbol.flags()) {
            elf_hidden.insert(name.clone());
        }
        if symbol.is_common() {
            definitions.insert(
                name,
                NativeSymbolDefinition {
                    kind: NativeSymbolKind::Data,
                    read_only: false,
                    binding: NativeSymbolBinding::Common,
                },
            );
            continue;
        }
        if symbol.is_undefined() {
            if !symbol.is_weak() {
                requirements.insert(name);
            }
            continue;
        }
        let kind = match symbol.kind() {
            SymbolKind::Text => NativeSymbolKind::Function,
            SymbolKind::Tls => NativeSymbolKind::ThreadLocal,
            _ => NativeSymbolKind::Data,
        };
        let read_only = match symbol.section_index() {
            Some(index) => {
                let section = file
                    .section_by_index(index)
                    .map_err(|cause| error(scoop_source::DiagnosticCode::E2305, cause))?;
                matches!(section.flags(),object::SectionFlags::Elf{sh_flags} if sh_flags & u64::from(elf::SHF_WRITE)==0)
                    || section
                        .name()
                        .map_err(|cause| error(scoop_source::DiagnosticCode::E2305, cause))?
                        .starts_with(".data.rel.ro")
            }
            None => true,
        };
        if definitions
            .insert(
                name.clone(),
                NativeSymbolDefinition {
                    kind,
                    read_only,
                    binding: NativeSymbolBinding::from_weak(
                        symbol.is_weak() || matches!(symbol.flags(),object::SymbolFlags::Elf{st_info,..} if st_info>>4 == elf::STB_GNU_UNIQUE),
                    ),
                },
            )
            .is_some()
        {
            return Err(error(
                scoop_source::DiagnosticCode::E2306,
                format!("duplicate native definition {name}"),
            ));
        }
    }
    Ok(NativeObjectInfo {
        definitions,
        requirements,
        elf_hidden,
    })
}

#[cfg(all(
    test,
    any(
        all(
            target_os = "linux",
            any(target_arch = "x86_64", target_arch = "aarch64")
        ),
        all(target_os = "macos", target_arch = "aarch64")
    )
))]
mod tests;
