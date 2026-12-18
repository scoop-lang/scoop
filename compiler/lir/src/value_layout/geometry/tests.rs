use super::*;

const TARGET: crate::LirTargetProfile = crate::target_fixtures::DARWIN_AARCH64;

#[test]
fn failed_append_keeps_the_checked_prefix_and_cannot_wrap() {
    let prefix = StorageGeometryV1::new(TARGET.data_layout(), u64::MAX, 1).unwrap();
    let mut cursor = StorageLayoutCursorV1::with_prefix(prefix);
    assert!(matches!(
        cursor.push(StorageGeometryV1::new(TARGET.data_layout(), 1, 1).unwrap()),
        Err(TypeInstanceShapeError::SizeOverflow)
    ));
    assert_eq!(cursor.finish().unwrap(), prefix);
}

#[test]
fn zst_placement_never_advances_a_complete_base_prefix() {
    let prefix = StorageGeometryV1::new(TARGET.data_layout(), 24, 8).unwrap();
    let mut cursor = StorageLayoutCursorV1::with_prefix(prefix);
    assert_eq!(
        cursor
            .push(StorageGeometryV1::new(TARGET.data_layout(), 0, 16).unwrap())
            .unwrap()
            .offset(),
        0
    );
    assert_eq!(
        cursor
            .push(StorageGeometryV1::new(TARGET.data_layout(), 1, 1).unwrap())
            .unwrap()
            .offset(),
        24
    );
    let result = cursor.finish().unwrap();
    assert_eq!((result.size(), result.alignment().get()), (32, 16));
}

#[test]
fn tail_padding_cannot_wrap_the_address_domain() {
    let mut cursor =
        StorageLayoutCursorV1::new(TARGET.data_layout(), StoragePlacementPolicyV1::Ordinary)
            .unwrap();
    cursor
        .push(StorageGeometryV1::new(TARGET.data_layout(), u64::MAX, 1).unwrap())
        .unwrap();
    cursor
        .push(StorageGeometryV1::new(TARGET.data_layout(), 0, 16).unwrap())
        .unwrap();
    assert!(matches!(
        cursor.finish(),
        Err(TypeInstanceShapeError::SizeOverflow)
    ));
}

#[test]
fn enum_region_preserves_unpadded_shared_size_and_an_empty_region_position() {
    let mut cursor =
        StorageLayoutCursorV1::new(TARGET.data_layout(), StoragePlacementPolicyV1::Ordinary)
            .unwrap();
    cursor
        .push(StorageGeometryV1::new(TARGET.data_layout(), 8, 8).unwrap())
        .unwrap();
    assert_eq!(
        cursor
            .reserve_region(0, NonZeroPow2::new(8).unwrap())
            .unwrap()
            .offset(),
        8
    );
    assert_eq!(
        cursor
            .reserve_region(24, NonZeroPow2::new(16).unwrap())
            .unwrap()
            .offset(),
        16
    );
    assert_eq!(
        cursor
            .push(StorageGeometryV1::new(TARGET.data_layout(), 8, 8).unwrap())
            .unwrap()
            .offset(),
        40
    );
    let shape = cursor.finish().unwrap();
    assert_eq!((shape.size(), shape.alignment().get()), (48, 16));
}

#[test]
fn byte_geometry_does_not_apply_native_collector_limits() {
    let size = TARGET.contract().maximum_managed_object_size() + 1;
    let geometry = StorageGeometryV1::new(TARGET.data_layout(), size, 32).unwrap();
    assert_eq!(geometry.size(), size);
    assert_eq!(geometry.alignment().get(), 32);
}

const fn word32(long_alignment: u8) -> TargetDataLayout {
    let mut data = *TARGET.data_layout();
    data.data_pointer = crate::PointerRepresentation::new(
        crate::ScalarLayout::new(4, 4),
        crate::PointerNullEncoding::AllZeroBits,
        crate::InternalPointerCarrier::BitPreservingU32,
    );
    data.scalar_layouts[4] = crate::ScalarLayout::new(8, long_alignment);
    data
}

#[test]
fn pointer_size_and_long_alignment_are_independent() {
    const ALIGN4: TargetDataLayout = word32(4);
    const ALIGN8: TargetDataLayout = word32(8);
    for (layout, expected) in [(&ALIGN4, (4, 12, 4)), (&ALIGN8, (8, 16, 8))] {
        let scalar = |ty: crate::ScalarLayout| {
            StorageGeometryV1::new(layout, ty.size_bytes(), ty.alignment_bytes()).unwrap()
        };
        let mut cursor =
            StorageLayoutCursorV1::new(layout, StoragePlacementPolicyV1::Ordinary).unwrap();
        let data = cursor.push(scalar(layout.data_pointer.layout())).unwrap();
        let length = cursor
            .push(scalar(layout.scalar_layout(crate::BackendScalarKind::I64)))
            .unwrap();
        let buffer = cursor.finish().unwrap();
        assert_eq!(data.offset(), 0);
        assert_eq!(
            (length.offset(), buffer.size(), buffer.alignment().get()),
            expected
        );
    }
}

#[test]
fn memory32_rejects_unrepresentable_offsets_and_tail_padding() {
    const DATA: TargetDataLayout = word32(8);
    let prefix = StorageGeometryV1::new(&DATA, u32::MAX as u64, 1).unwrap();
    let mut cursor = StorageLayoutCursorV1::with_prefix(prefix);
    assert_eq!(
        cursor.push(StorageGeometryV1::new(&DATA, 1, 1).unwrap()),
        Err(TypeInstanceShapeError::SizeOverflow)
    );
    cursor
        .push(StorageGeometryV1::new(&DATA, 0, 8).unwrap())
        .unwrap();
    assert_eq!(cursor.finish(), Err(TypeInstanceShapeError::SizeOverflow));
}

#[test]
fn interface_slots_use_their_own_pointer_layouts() {
    const fn profile(
        object: u8,
        object_align: u8,
        table: u8,
        table_align: u8,
    ) -> crate::TargetLayoutDescription {
        crate::TargetLayoutDescription {
            managed_pointer: crate::ScalarLayout::new(object, object_align),
            metadata_pointer: crate::ScalarLayout::new(table, table_align),
            ..*TARGET.description()
        }
    }
    const CASES: &[(crate::TargetLayoutDescription, u64, u64, u64)] = &[
        (profile(4, 4, 4, 4), 4, 8, 4),
        (profile(4, 4, 8, 8), 8, 16, 8),
        (profile(8, 4, 4, 4), 8, 12, 4),
    ];
    for (description, offset, size, alignment) in CASES {
        let (offset, size, alignment) = (*offset, *size, *alignment);
        let table = description.metadata_pointer;
        const ID: crate::TargetProfileId = TARGET.id();
        let target = crate::LirTargetProfile::new(&ID, description);
        let pair = target.interface_layout();
        assert_eq!(
            crate::NullNicheKind::Interface.layout(target),
            (size, alignment)
        );
        assert_eq!(target.interface_table_offset(2), 5 * table.size_bytes());
        assert_eq!(target.dispatch_slot_stride().get(), 8);
        assert_eq!(
            (
                pair.table_offset,
                pair.storage.size(),
                pair.storage.alignment().get()
            ),
            (offset, size, alignment)
        );
    }
}

#[test]
fn byte_offsets_after_a_native32_interface_niche_follow_the_declared_fields() {
    const ID: crate::TargetProfileId = TARGET.id();
    const WORD: crate::ScalarLayout = crate::ScalarLayout::new(4, 4);
    const DESCRIPTION: crate::TargetLayoutDescription = crate::TargetLayoutDescription {
        data_layout: word32(4),
        managed_pointer: WORD,
        metadata_pointer: WORD,
        ..*TARGET.description()
    };
    let target = crate::LirTargetProfile::new(&ID, &DESCRIPTION);
    assert_eq!(target.object_header_layout().size(), 12);
    let mut enums = crate::EnumDefs::default();
    let id = enums.alloc(crate::EnumDef {
        exact_type: crate::tests::test_physical_exact(
            "OptionalInterface",
            scoop_identity::SourceNominalKind::Enum,
        ),
        name: "OptionalInterface".into(),
        repr: crate::EnumRepr::Niche {
            kind: crate::NullNicheKind::Interface,
            payload_variant: 1,
        },
        scan: crate::RefScan::References(vec![0]),
    });
    let offsets = target
        .native_field_offsets(
            &[
                crate::LirType::Enum(id),
                crate::MANAGED_PTR,
                crate::CODE_PTR,
            ],
            &crate::StructDefs::default(),
            &enums,
        )
        .unwrap();
    assert_eq!(offsets, [0, 8, 16]);
}
