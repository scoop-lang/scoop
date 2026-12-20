use std::num::NonZeroU32;

use object::read::elf::{SectionHeader, Sym};
use object::{ObjectSection, ObjectSymbol, elf};

use super::*;
use crate::link_object::object_envelope::*;

pub fn validate_elf_object_envelope_v1(
    bytes: &[u8],
    target: TargetProfileId,
) -> Result<ValidatedObjectEnvelopeV1, ElfObjectError> {
    let (object_target, architecture) = ElfArchitecture::select(target)?;
    if architecture == ElfArchitecture::Arm {
        let file = object::read::elf::ElfFile32::parse(bytes).map_err(error)?;
        if !file.is_little_endian()
            || file.kind() != ObjectKind::Relocatable
            || file.architecture() != architecture.object_architecture()
        {
            return Err(error(
                "expected a little-endian ARM ELF32 relocatable object",
            ));
        }
        architecture.check_flags(file.elf_header().e_flags(file.endian()))?;
        let rels = relocations::read_rel(&file, architecture)?;
        return collect(&file, bytes, target, object_target, &rels);
    }
    let object = ValidatedElfObject::read(bytes, target)?;
    collect(
        object.file(),
        bytes,
        target,
        object.object_target,
        object.relocations(),
    )
}

fn collect<'data, H: FileHeader>(
    file: &object::read::elf::ElfFile<'data, H>,
    bytes: &'data [u8],
    target: TargetProfileId,
    object_target: ObjectTargetProfileV1,
    relocations: &[ElfRelocation],
) -> Result<ValidatedObjectEnvelopeV1, ElfObjectError> {
    let endian = file.endian();
    let mut sections = Vec::new();
    for section in file.sections() {
        let header = section.elf_section_header();
        sections.push(ObservedObjectSectionV1 {
            segment_name: Default::default(),
            section_name: section.name_bytes().map_err(error)?.to_vec(),
            virtual_address: section.address(),
            file_offset: section.file_range().map(|r| r.0),
            flags: ObjectSectionFlagsV1::Elf {
                section_type: header.sh_type(endian),
                flags: header.sh_flags(endian).into(),
                entry_size: header.sh_entsize(endian).into(),
            },
            byte_size: section.size(),
            alignment_power: section.align().max(1).trailing_zeros(),
        });
    }
    let mut symbols = Vec::new();
    for (index, raw) in file.elf_symbol_table().enumerate() {
        // object intentionally excludes ELF's null entry from symbol_by_index.
        // Retain it here so every relocation keeps its original table index.
        if index.0 == 0 {
            symbols.push(ObservedObjectSymbolV1 {
                table_index: 0,
                name: Default::default(),
                kind: ObjectSymbolKindV1::FileMetadata,
                section_ordinal: None,
                value: 0,
                attributes: ObjectSymbolAttributesV1::Elf {
                    size: 0,
                    info: 0,
                    other: 0,
                },
            });
            continue;
        }
        let symbol = file.symbol_by_index(index).map_err(error)?;
        let name = symbol.name_bytes().map_err(error)?.into();
        let section_ordinal = symbol
            .section_index()
            .map(|s| {
                u32::try_from(s.0).map_err(error).and_then(|s| {
                    NonZeroU32::new(s).ok_or_else(|| error("null definition section"))
                })
            })
            .transpose()?;
        let kind = classify_symbol(
            index.0,
            raw.st_info(),
            symbol.is_undefined(),
            section_ordinal,
        );
        symbols.push(ObservedObjectSymbolV1 {
            table_index: u32::try_from(index.0).map_err(error)?,
            name,
            kind,
            section_ordinal,
            value: symbol.address(),
            attributes: ObjectSymbolAttributesV1::Elf {
                size: symbol.size(),
                info: raw.st_info(),
                other: raw.st_other(),
            },
        });
    }
    let relocations = relocations
        .iter()
        .map(|r| {
            let section = file.section_by_index(r.section).map_err(error)?;
            let offset = usize::try_from(r.offset).map_err(error)?;
            let mut value = [0; 8];
            let width = usize::from(r.width);
            let field = section
                .data()
                .map_err(error)?
                .get(offset..offset + width)
                .ok_or_else(|| error("ELF relocation field outside section"))?;
            value
                .get_mut(..width)
                .ok_or_else(|| error("ELF relocation field exceeds 64 bits"))?
                .copy_from_slice(field);
            Ok(ObservedObjectRelocationV1 {
                containing_section_ordinal: NonZeroU32::new(
                    u32::try_from(r.section.0).map_err(error)?,
                )
                .ok_or_else(|| error("null relocation section"))?,
                offset: r.offset,
                encoded_value: u64::from_le_bytes(value),
                shape: ObjectRelocationShapeV1::SymbolWithAddend {
                    machine: object_target.machine(),
                    kind: r.kind,
                    target_symbol: u32::try_from(r.symbol.0).map_err(error)?,
                    addend: r.addend,
                    storage_width: r.width,
                },
            })
        })
        .collect::<Result<_, ElfObjectError>>()?;
    Ok(ValidatedObjectEnvelopeV1 {
        byte_length: bytes.len() as u64,
        format: ObjectEnvelopeFormatV1::new(target, object_target),
        sections,
        symbols,
        relocations,
    })
}

fn classify_symbol(
    index: usize,
    info: u8,
    undefined: bool,
    section: Option<NonZeroU32>,
) -> ObjectSymbolKindV1 {
    let (binding, kind) = (info >> 4, info & 15);
    if index == 0 || (binding == elf::STB_LOCAL && kind == elf::STT_FILE) {
        return ObjectSymbolKindV1::FileMetadata;
    }
    if binding == elf::STB_LOCAL && kind == elf::STT_SECTION && section.is_some() {
        return ObjectSymbolKindV1::SectionBase;
    }
    if undefined {
        return ObjectSymbolKindV1::ExternalUndefined;
    }
    match binding {
        elf::STB_LOCAL => ObjectSymbolKindV1::LocalSectionDefinition,
        elf::STB_GLOBAL | elf::STB_GNU_UNIQUE => ObjectSymbolKindV1::ExternalStrongDefinition,
        elf::STB_WEAK => ObjectSymbolKindV1::ExternalWeakDefinition,
        _ => ObjectSymbolKindV1::FileMetadata,
    }
}
