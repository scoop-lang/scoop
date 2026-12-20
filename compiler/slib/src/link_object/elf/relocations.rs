use super::*;
use object::elf;
use object::read::elf::{Rela, SectionHeader};

pub(super) fn read(
    file: &ElfFile64<'_>,
    architecture: ElfArchitecture,
) -> Result<Vec<ElfRelocation>, ElfObjectError> {
    let endian = file.endian();
    let mut result = Vec::new();
    for section in file.elf_section_table().iter() {
        if matches!(
            section.sh_type(endian),
            elf::SHT_REL | elf::SHT_RELR | elf::SHT_CREL
        ) {
            return Err(error("this ELF target requires RELA relocation tables"));
        }
        let Some((relocations, symbols)) = section.rela(endian, file.data()).map_err(error)? else {
            continue;
        };
        if section.sh_entsize(endian) != 24 || symbols != file.elf_symbol_table().section() {
            return Err(error("invalid RELA entry size or symbol table"));
        }
        let target = SectionIndex(section.sh_info(endian) as usize);
        let target_section = file.elf_section_table().section(target).map_err(error)?;
        if target.0 == 0 || target_section.sh_type(endian) == elf::SHT_NOBITS {
            return Err(error("RELA target has no file-backed storage"));
        }
        for relocation in relocations {
            let kind = relocation.r_type(endian, false);
            let width = architecture.relocation_width(kind)?;
            let offset = relocation.r_offset(endian);
            if offset
                .checked_add(u64::from(width))
                .is_none_or(|end| end > target_section.sh_size(endian))
            {
                return Err(error("relocation write extends past its section"));
            }
            let symbol = SymbolIndex(relocation.r_sym(endian, false) as usize);
            // The null symbol denotes the absolute zero base in ELF RELA.
            if symbol.0 >= file.elf_symbol_table().len() {
                return Err(error("relocation references a missing symbol"));
            }
            result.push(ElfRelocation {
                section: target,
                offset,
                symbol,
                addend: relocation.r_addend(endian),
                kind,
                width,
            });
        }
    }
    // Preserve the order of records that operate on the same location.
    result.sort_by_key(|relocation| (relocation.section.0, relocation.offset));
    Ok(result)
}

pub(super) fn read_rel(
    file: &object::read::elf::ElfFile32<'_>,
    architecture: ElfArchitecture,
) -> Result<Vec<ElfRelocation>, ElfObjectError> {
    use object::{ObjectSection, read::elf::Rel};
    let endian = file.endian();
    let mut result = Vec::new();
    for section in file.elf_section_table().iter() {
        if matches!(
            section.sh_type(endian),
            elf::SHT_RELA | elf::SHT_RELR | elf::SHT_CREL
        ) {
            return Err(error("ARM ELF requires REL relocations"));
        }
        let Some((records, symbols)) = section.rel(endian, file.data()).map_err(error)? else {
            continue;
        };
        if section.sh_entsize(endian) != 8 || symbols != file.elf_symbol_table().section() {
            return Err(error("invalid REL entry size or symbol table"));
        }
        let index = SectionIndex(section.sh_info(endian) as usize);
        let target = file.section_by_index(index).map_err(error)?;
        let data = target.data().map_err(error)?;
        for record in records {
            let kind = record.r_type(endian);
            let symbol = SymbolIndex(record.r_sym(endian) as usize);
            if symbol.0 >= file.elf_symbol_table().len() {
                return Err(error("REL references a missing symbol"));
            }
            let offset = record.r_offset(endian) as usize;
            let width = architecture.relocation_width(kind)?;
            let field = data
                .get(offset..offset + usize::from(width))
                .ok_or_else(|| error("REL field outside section"))?;
            // Only absolute data relocations are interpreted by the metadata reader.
            // Instruction bits remain intact for the ARM linker.
            let addend = if kind == elf::R_ARM_ABS32 {
                i64::from(i32::from_le_bytes(field.try_into().map_err(error)?))
            } else {
                0
            };
            result.push(ElfRelocation {
                section: index,
                offset: offset as u64,
                symbol,
                addend,
                kind,
                width,
            });
        }
    }
    result.sort_by_key(|relocation| (relocation.section.0, relocation.offset));
    Ok(result)
}
