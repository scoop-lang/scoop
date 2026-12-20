//! Project relocatable WebAssembly bodies and segments onto the same byte
//! ranges used by the other builtin object readers.
use super::object_envelope::*;
use super::{BuiltinObjectSectionRoleV1 as Role, ValidatedBuiltinObjectSectionInventoryV1};
use std::num::NonZeroU32;
use std::ops::Range;
use wasmparser::{
    KnownCustom, Linking, Parser, Payload, RelocationType, SymbolFlags, SymbolInfo, TypeRef,
};

type Result<T> = std::result::Result<T, String>;
fn error(cause: impl std::fmt::Display) -> String {
    cause.to_string()
}

pub(super) fn sections(
    bytes: &[u8],
    target: scoop_identity::TargetProfileId,
) -> Result<ValidatedBuiltinObjectSectionInventoryV1> {
    let mut ranges = Vec::new();
    let mut bodies = Vec::new();
    let mut data = Vec::new();
    let mut imports = Vec::new();
    let mut segments = Vec::new();
    let mut has_linking = false;
    let mut table = None;
    let mut reloc_sections = Vec::new();
    for item in Parser::new(0).parse_all(bytes) {
        let payload = item.map_err(error)?;
        if let Some((id, range)) = payload.as_section() {
            ranges.push((id, range));
        }
        match payload {
            Payload::ImportSection(reader) => {
                for imp in reader.into_imports() {
                    let imp = imp.map_err(error)?;
                    if matches!(imp.ty, TypeRef::Func(_)) {
                        imports.push(imp.name);
                    }
                }
            }
            Payload::CodeSectionEntry(body) => bodies.push(body.range()),
            Payload::DataSection(reader) => {
                for segment in reader {
                    let segment = segment.map_err(error)?;
                    data.push(segment.range.end - segment.data.len() as u64..segment.range.end);
                }
            }
            Payload::CustomSection(section) => match section.as_known() {
                KnownCustom::Linking(link) => {
                    has_linking = true;
                    for sub in link {
                        match sub.map_err(error)? {
                            Linking::SegmentInfo(info) => {
                                segments = info
                                    .into_iter()
                                    .collect::<std::result::Result<_, _>>()
                                    .map_err(error)?
                            }
                            Linking::SymbolTable(reader) => table = Some(reader),
                            _ => {}
                        }
                    }
                }
                KnownCustom::Reloc(reader) => reloc_sections.push(reader),
                _ => {}
            },
            _ => {}
        }
    }
    let mut sections = Vec::new();
    let mut roles = Vec::new();
    let mut add = |range: &Range<u64>, name: &str, alignment_power: u32, role: Role| {
        roles.push(role);
        sections.push(ObservedObjectSectionV1 {
            segment_name: Vec::new(),
            section_name: name.as_bytes().to_vec(),
            virtual_address: 0,
            file_offset: Some(range.start),
            flags: ObjectSectionFlagsV1::Wasm,
            byte_size: range.end - range.start,
            alignment_power,
        });
    };
    for range in &bodies {
        add(range, ".text", 0, Role::Text);
    }
    for (i, range) in data.iter().enumerate() {
        let segment = segments.get(i).ok_or("missing Wasm segment information")?;
        let role = if segment.name.starts_with(".rodata.str") {
            Role::CString
        } else if segment.name.starts_with(".rodata") || segment.name.starts_with(".data.rel.ro") {
            Role::ReadOnlyData
        } else if segment.name.starts_with(".bss") {
            Role::ZeroFill
        } else {
            Role::WritableData
        };
        add(range, segment.name, segment.alignment, role);
    }
    let mut symbols = Vec::new();
    // Clang emits an empty linking section for empty translation units.
    if !has_linking || (table.is_none() && (!bodies.is_empty() || !data.is_empty())) {
        return Err(error("missing Wasm linking symbol table"));
    }
    for symbol in table.into_iter().flatten() {
        let (name, flags, section, value, size) = match symbol.map_err(error)? {
            SymbolInfo::Func { flags, index, name } => {
                let index = index as usize;
                let name = name
                    .or_else(|| imports.get(index).copied())
                    .ok_or("unnamed Wasm function")?;
                if let Some(index) = index.checked_sub(imports.len()) {
                    let body = bodies.get(index).ok_or("invalid Wasm function index")?;
                    (name, flags, Some(index), 0, body.end - body.start)
                } else {
                    (name, flags, None, 0, 0)
                }
            }
            SymbolInfo::Data {
                flags,
                name,
                symbol,
            } => {
                if let Some(def) = symbol {
                    let range = data
                        .get(def.index as usize)
                        .ok_or("invalid Wasm data index")?;
                    if u64::from(def.offset) + u64::from(def.size) > range.end - range.start {
                        return Err(error("Wasm symbol extends past its data segment"));
                    }
                    (
                        name,
                        flags,
                        Some(bodies.len() + def.index as usize),
                        u64::from(def.offset),
                        u64::from(def.size),
                    )
                } else {
                    (name, flags, None, 0, 0)
                }
            }
            _ => ("", SymbolFlags::empty(), None, 0, 0),
        };
        let kind = if name.is_empty() {
            ObjectSymbolKindV1::FileMetadata
        } else if flags.contains(SymbolFlags::UNDEFINED) {
            ObjectSymbolKindV1::ExternalUndefined
        } else if flags.contains(SymbolFlags::BINDING_LOCAL) {
            ObjectSymbolKindV1::LocalSectionDefinition
        } else if flags.contains(SymbolFlags::BINDING_WEAK) {
            ObjectSymbolKindV1::ExternalWeakDefinition
        } else {
            ObjectSymbolKindV1::ExternalStrongDefinition
        };
        symbols.push(ObservedObjectSymbolV1 {
            table_index: symbols.len() as u32,
            name: name.as_bytes().into(),
            kind,
            section_ordinal: section.and_then(|i| NonZeroU32::new(i as u32 + 1)),
            value,
            attributes: ObjectSymbolAttributesV1::Wasm {
                size,
                hidden: flags.contains(SymbolFlags::VISIBILITY_HIDDEN),
                weak: flags.contains(SymbolFlags::BINDING_WEAK),
            },
        });
    }
    let mut relocations = Vec::new();
    for reader in reloc_sections {
        let (id, range) = ranges
            .get(reader.section_index() as usize)
            .ok_or("invalid Wasm relocation section")?;
        let (extents, base) = match id {
            10 => (&bodies, 0),
            11 => (&data, bodies.len()),
            _ => continue,
        };
        for record in reader.entries() {
            let r = record.map_err(error)?;
            // Type and table numbers do not reference a linker symbol.
            if matches!(
                r.ty,
                RelocationType::TypeIndexLeb | RelocationType::TableNumberLeb
            ) {
                continue;
            }
            let sym = symbols
                .get(r.index as usize)
                .ok_or("invalid Wasm relocation symbol")?;
            if sym.kind() == ObjectSymbolKindV1::FileMetadata {
                continue;
            }
            let start = range.start + u64::from(r.offset);
            let n = extents.partition_point(|extent| extent.end <= start);
            let extent = extents.get(n).ok_or("Wasm relocation outside section")?;
            let width = r.ty.extent();
            if start < extent.start || start + width as u64 > extent.end || width > 8 {
                return Err(error("invalid wasm32 relocation field"));
            }
            let mut encoded = [0; 8];
            encoded[..width].copy_from_slice(&bytes[start as usize..start as usize + width]);
            relocations.push(ObservedObjectRelocationV1 {
                containing_section_ordinal: NonZeroU32::new((base + n + 1) as u32)
                    .ok_or("invalid Wasm section")?,
                offset: start - extent.start,
                encoded_value: u64::from_le_bytes(encoded),
                shape: ObjectRelocationShapeV1::SymbolWithAddend {
                    machine: scoop_lir::ObjectMachineV1::Wasm32,
                    kind: r.ty as u32,
                    target_symbol: r.index,
                    addend: r.addend,
                    storage_width: width as u8,
                },
            });
        }
    }
    Ok(ValidatedBuiltinObjectSectionInventoryV1 {
        envelope: ValidatedObjectEnvelopeV1 {
            byte_length: bytes.len() as u64,
            format: ObjectEnvelopeFormatV1::new(target, scoop_lir::ObjectTargetProfileV1::Wasm32),
            sections,
            symbols,
            relocations,
        }
        .into(),
        roles: roles.into(),
    })
}
