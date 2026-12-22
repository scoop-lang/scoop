use super::*;
use crate::link_object::{
    BuiltinObjectSectionRoleV1, MachORelocationShapeV1, ObjectEnvelopeFormatV1,
    ObjectRelocationShapeV1, ObjectRelocationTargetV1, ObjectSectionFlagsV1,
    ObjectSymbolAttributesV1, ObjectSymbolKindV1, ObservedObjectRelocationV1,
    ObservedObjectSymbolV1, ValidatedObjectEnvelopeV1,
};
use std::sync::Arc;

#[test]
fn elf_section_symbol_page_and_load_select_the_same_constant() {
    use object::elf::{R_AARCH64_ADR_PREL_PG_HI21, R_AARCH64_LDST128_ABS_LO12_NC};
    let section = NonZeroU32::new(4).unwrap();
    let pools = LiteralPools(vec![LiteralPool {
        section,
        address: 0,
        width: 16,
        string_ends: None,
        bytes: [vec![0x11; 16], vec![0x22; 16]].concat(),
    }]);
    for kind in [R_AARCH64_ADR_PREL_PG_HI21, R_AARCH64_LDST128_ABS_LO12_NC] {
        let form = |addend| VerifiedObjectRelocationFormV1::SymbolWithAddend {
            machine: scoop_lir::ObjectMachineV1::Aarch64,
            kind,
            storage_width: 4,
            addend,
        };
        for (offset, byte) in [(0, 0x11), (16, 0x22)] {
            let mut canonical = form(offset);
            let literal = pools
                .rebase_elf_section_literal(section, &mut canonical)
                .unwrap();
            assert_eq!(literal, ObjectLiteral::Bytes16([byte; 16]));
            assert_eq!(canonical, form(0));
        }
        for offset in [-16, 8, 32] {
            let mut canonical = form(offset);
            assert!(
                pools
                    .rebase_elf_section_literal(section, &mut canonical)
                    .is_none()
            );
            assert_eq!(canonical, form(offset));
        }
    }
}

#[test]
fn elf_cst32_page_and_add_select_the_full_element() {
    use object::elf::*;
    let bytes: Vec<u8> = (0..64).collect();
    let section = ObservedObjectSectionV1 {
        segment_name: Vec::new(),
        section_name: b".rodata.cst32".to_vec(),
        virtual_address: 0,
        file_offset: Some(0),
        flags: ObjectSectionFlagsV1::Elf {
            section_type: SHT_PROGBITS,
            flags: u64::from(SHF_ALLOC | SHF_MERGE),
            entry_size: 32,
        },
        byte_size: 64,
        alignment_power: 3,
    };
    let ordinal = NonZeroU32::new(1).unwrap();
    let width = literal_width(&section).unwrap();
    let pool = read_pool(&bytes, &section, ordinal, 0, width, section.byte_size()).unwrap();
    let pools = LiteralPools(vec![pool]);
    for kind in [R_AARCH64_ADR_PREL_PG_HI21, R_AARCH64_ADD_ABS_LO12_NC] {
        let form = |addend| VerifiedObjectRelocationFormV1::SymbolWithAddend {
            machine: scoop_lir::ObjectMachineV1::Aarch64,
            kind,
            storage_width: 4,
            addend,
        };
        for offset in [0, 32] {
            let mut canonical = form(offset as i64);
            let literal = pools
                .rebase_elf_section_literal(ordinal, &mut canonical)
                .unwrap();
            assert_eq!(literal.bytes(), &bytes[offset..offset + 32]);
            assert_eq!(canonical, form(0));
        }
        assert!(
            pools
                .rebase_elf_section_literal(ordinal, &mut form(8))
                .is_none()
        );
    }
}

#[test]
fn elf_mergeable_strings_use_complete_code_units_and_stop_at_the_terminator() {
    use object::elf::*;
    let bytes: Vec<_> = [0x41u32, 0x96ea, 0x1f680, 0, 0x55, 0]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    let mut section = ObservedObjectSectionV1 {
        segment_name: Vec::new(),
        section_name: b".rodata.str4.4".to_vec(),
        virtual_address: 0,
        file_offset: Some(0),
        flags: ObjectSectionFlagsV1::Elf {
            section_type: SHT_PROGBITS,
            flags: u64::from(SHF_ALLOC | SHF_MERGE | SHF_STRINGS),
            entry_size: 4,
        },
        byte_size: bytes.len() as u64,
        alignment_power: 2,
    };
    let ordinal = NonZeroU32::new(1).unwrap();
    let width = literal_width(&section).unwrap();
    let pool = read_pool(&bytes, &section, ordinal, 0, width, section.byte_size()).unwrap();
    let pools = LiteralPools(vec![pool]);
    for (start, end) in [(0, 16), (4, 16), (12, 16), (16, 24)] {
        let mut form = VerifiedObjectRelocationFormV1::SymbolWithAddend {
            machine: scoop_lir::ObjectMachineV1::Aarch64,
            kind: R_AARCH64_ADD_ABS_LO12_NC,
            storage_width: 4,
            addend: start as i64,
        };
        assert_eq!(
            pools
                .rebase_elf_section_literal(ordinal, &mut form)
                .unwrap()
                .bytes(),
            &bytes[start..end]
        );
        assert!(matches!(
            form,
            VerifiedObjectRelocationFormV1::SymbolWithAddend { addend: 0, .. }
        ));
    }
    assert!(pools.at(ordinal, 1).is_none());
    assert!(pools.at(ordinal, 24).is_none());
    assert!(read_pool(&bytes, &section, ordinal, 0, width, 20).is_err());
    section.flags = ObjectSectionFlagsV1::Elf {
        section_type: SHT_PROGBITS,
        flags: u64::from(SHF_ALLOC),
        entry_size: 0,
    };
    assert_eq!(literal_width(&section), None);
}

#[test]
fn distinct_referenced_tables_in_one_section_keep_their_own_bytes() {
    let (bytes, mut sections) = table();
    let mut second = sections.envelope.symbols[0].clone();
    second.table_index = 1;
    second.name = b"second_table".as_slice().into();
    second.value = 12;
    Arc::make_mut(&mut sections.envelope).symbols.push(second);
    let mut relocation = sections.envelope.relocations[0];
    relocation.shape = ObjectRelocationShapeV1::MachO {
        machine: scoop_lir::ObjectMachineV1::Aarch64,
        shape: MachORelocationShapeV1::PageOffset12 {
            target: ObjectRelocationTargetV1::SymbolTableIndex(1),
            explicit_addend: None,
        },
    };
    Arc::make_mut(&mut sections.envelope)
        .relocations
        .push(relocation);
    let pools = LiteralPools::read(&bytes, &sections, &[]).unwrap();
    let ordinal = NonZeroU32::new(2).unwrap();
    assert_eq!(pools.at(ordinal, 4).unwrap().bytes(), &bytes[4..12]);
    assert_eq!(pools.at(ordinal, 12).unwrap().bytes(), &bytes[12..]);
    assert!(pools.at(ordinal, 5).is_none());
    assert!(pools.at(ordinal, 24).is_none());
}

#[test]
fn local_table_preserves_the_complete_referenced_byte_span() {
    let (bytes, sections) = table();
    let pools = LiteralPools::read(&bytes, &sections, &[]).unwrap();
    let ordinal = NonZeroU32::new(2).unwrap();
    assert_eq!(pools.at(ordinal, 4).unwrap().bytes(), &bytes[4..]);
    assert!(pools.at(ordinal, 5).is_none());
    assert!(pools.at(ordinal, 24).is_none());
}

#[test]
fn unreferenced_writable_and_relocated_data_are_not_local_tables() {
    let (bytes, sections) = table();
    let mut unreferenced = sections.clone();
    Arc::make_mut(&mut unreferenced.envelope)
        .relocations
        .clear();
    let mut writable = sections.clone();
    Arc::make_mut(&mut writable.envelope).sections[1].segment_name = b"__DATA".to_vec();
    Arc::make_mut(&mut writable.envelope).sections[1].section_name = b"__data".to_vec();
    Arc::make_mut(&mut writable.roles)[1] = BuiltinObjectSectionRoleV1::WritableData;
    let mut relocated = sections;
    let mut relocation = relocated.envelope.relocations[0];
    relocation.containing_section_ordinal = NonZeroU32::new(2).unwrap();
    Arc::make_mut(&mut relocated.envelope)
        .relocations
        .push(relocation);
    for sections in [unreferenced, writable, relocated] {
        assert!(
            LiteralPools::read(&bytes, &sections, &[])
                .unwrap()
                .0
                .is_empty()
        );
    }
}

#[test]
fn fixed_width_literals_keep_their_element_bounds() {
    let (bytes, mut sections) = table();
    Arc::make_mut(&mut sections.envelope).sections[1].section_name = b"__literal4".to_vec();
    let pools = LiteralPools::read(&bytes, &sections, &[]).unwrap();
    let ordinal = NonZeroU32::new(2).unwrap();
    assert_eq!(pools.at(ordinal, 4).unwrap().bytes(), &[1, 2, 3, 4]);
    assert_eq!(pools.at(ordinal, 8).unwrap().bytes(), &[5, 6, 7, 8]);
    assert!(pools.at(ordinal, 5).is_none());
    assert!(pools.at(ordinal, 24).is_none());
}

#[test]
fn local_table_starts_at_its_referenced_symbol_after_other_constants() {
    let (bytes, mut sections) = table();
    Arc::make_mut(&mut sections.envelope).symbols[0].value = 12;
    let pools = LiteralPools::read(&bytes, &sections, &[]).unwrap();
    let ordinal = NonZeroU32::new(2).unwrap();
    assert_eq!(pools.at(ordinal, 12).unwrap().bytes(), &bytes[12..]);
    assert!(pools.at(ordinal, 4).is_none());
    assert!(pools.at(ordinal, 13).is_none());
}

#[test]
fn local_tables_end_at_adjacent_tables_and_owned_constants() {
    let (_, mut sections) = table();
    for address in [8, 12, 20] {
        add_table(&mut sections, address);
    }
    let ordinal = NonZeroU32::new(2).unwrap();
    let atoms = [4..8, 16..20];
    assert_eq!(
        tables::ranges(&sections, ordinal, &atoms),
        [8..12, 12..16, 20..24]
    );
}

#[test]
fn several_table_payloads_and_their_relocations_remain_separate() {
    let (bytes, mut sections) = table();
    add_table(&mut sections, 12);
    let ordinal = NonZeroU32::new(2).unwrap();
    let pools = LiteralPools::read(&bytes, &sections, &[]).unwrap();
    assert_eq!(pools.at(ordinal, 4).unwrap().bytes(), &bytes[4..12]);
    assert_eq!(pools.at(ordinal, 12).unwrap().bytes(), &bytes[12..]);
    assert!(pools.at(ordinal, 8).is_none());

    let mut relocation = sections.envelope.relocations[0];
    relocation.containing_section_ordinal = ordinal;
    Arc::make_mut(&mut sections.envelope)
        .relocations
        .push(relocation);
    let pools = LiteralPools::read(&bytes, &sections, &[]).unwrap();
    assert!(pools.at(ordinal, 4).is_none());
    assert_eq!(pools.at(ordinal, 12).unwrap().bytes(), &bytes[12..]);
}

fn add_table(sections: &mut ValidatedBuiltinObjectSectionInventoryV1, address: u64) {
    let index = sections.envelope.symbols.len() as u32;
    let mut symbol = sections.envelope.symbols[0].clone();
    symbol.table_index = index;
    symbol.value = address;
    Arc::make_mut(&mut sections.envelope).symbols.push(symbol);
    let mut relocation = sections.envelope.relocations[0];
    relocation.shape = ObjectRelocationShapeV1::MachO {
        machine: scoop_lir::ObjectMachineV1::Aarch64,
        shape: MachORelocationShapeV1::Page21 {
            target: ObjectRelocationTargetV1::SymbolTableIndex(index),
            explicit_addend: None,
        },
    };
    Arc::make_mut(&mut sections.envelope)
        .relocations
        .push(relocation);
}

fn table() -> (Vec<u8>, ValidatedBuiltinObjectSectionInventoryV1) {
    let bytes: Vec<u8> = [0, 0, 0, 0].into_iter().chain(1..=20).collect();
    let sections = vec![
        ObservedObjectSectionV1 {
            segment_name: b"__TEXT".to_vec(),
            section_name: b"__text".to_vec(),
            virtual_address: 0,
            file_offset: Some(0),
            flags: ObjectSectionFlagsV1::MachO(object::macho::S_ATTR_PURE_INSTRUCTIONS),
            byte_size: 4,
            alignment_power: 2,
        },
        ObservedObjectSectionV1 {
            segment_name: b"__TEXT".to_vec(),
            section_name: b"__const".to_vec(),
            virtual_address: 4,
            file_offset: Some(4),
            flags: ObjectSectionFlagsV1::MachO(object::macho::S_REGULAR),
            byte_size: 20,
            alignment_power: 0,
        },
    ];
    let envelope = ValidatedObjectEnvelopeV1 {
        byte_length: bytes.len() as u64,
        format: ObjectEnvelopeFormatV1::new(
            scoop_target_data::DARWIN_AARCH64_ID,
            scoop_lir::ObjectTargetProfileV1::MachOAarch64,
        ),
        sections,
        symbols: vec![ObservedObjectSymbolV1 {
            table_index: 0,
            name: b"ltmp1".as_slice().into(),
            kind: ObjectSymbolKindV1::LocalSectionDefinition,
            section_ordinal: NonZeroU32::new(2),
            value: 4,
            attributes: ObjectSymbolAttributesV1::MachO {
                no_dead_strip: false,
                private_external: false,
            },
        }],
        relocations: vec![ObservedObjectRelocationV1 {
            containing_section_ordinal: NonZeroU32::new(1).unwrap(),
            offset: 0,
            encoded_value: 0,
            shape: ObjectRelocationShapeV1::MachO {
                machine: scoop_lir::ObjectMachineV1::Aarch64,
                shape: MachORelocationShapeV1::Page21 {
                    target: ObjectRelocationTargetV1::SymbolTableIndex(0),
                    explicit_addend: None,
                },
            },
        }],
    };
    (
        bytes,
        ValidatedBuiltinObjectSectionInventoryV1 {
            envelope: envelope.into(),
            roles: vec![
                BuiltinObjectSectionRoleV1::Text,
                BuiltinObjectSectionRoleV1::ReadOnlyData,
            ]
            .into(),
        },
    )
}

#[test]
fn macho_cstring_table_keeps_the_whole_terminated_literal() {
    let bytes = [b'a', 0, 0, 4, 3, 5, 1, 0, b'z', 0];
    let section = ObservedObjectSectionV1 {
        segment_name: b"__TEXT".to_vec(),
        section_name: b"__cstring".to_vec(),
        virtual_address: 0x850,
        file_offset: Some(0),
        flags: ObjectSectionFlagsV1::MachO(object::macho::S_CSTRING_LITERALS),
        byte_size: bytes.len() as u64,
        alignment_power: 0,
    };
    let ordinal = NonZeroU32::new(2).unwrap();
    let unit = literal_width(&section).unwrap();
    assert_eq!(unit, 1);
    let pool = read_pool(&bytes, &section, ordinal, 0x850, unit, 10).unwrap();
    let pools = LiteralPools(vec![pool]);
    assert_eq!(pools.at(ordinal, 0x853).unwrap().bytes(), &[4, 3, 5, 1, 0]);
    assert_eq!(pools.at(ordinal, 0x858).unwrap().bytes(), &[b'z', 0]);
    assert!(pools.at(ordinal, 0x85a).is_none());
    assert!(read_pool(&bytes, &section, ordinal, 0x850, unit, 7).is_err());
}
