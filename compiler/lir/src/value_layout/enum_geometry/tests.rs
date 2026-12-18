use super::*;

const TARGET: crate::LirTargetProfile = crate::target_fixtures::DARWIN_AARCH64;

fn geometry(size: u64, alignment: u64) -> StorageGeometryV1 {
    StorageGeometryV1::new(TARGET.data_layout(), size, alignment).unwrap()
}

fn pure(size: u64, alignment: u64) -> EnumFieldGeometryV1 {
    EnumFieldGeometryV1::new(geometry(size, alignment), &RefScan::None).unwrap()
}

fn refs(size: u64, offsets: &[u64]) -> EnumFieldGeometryV1 {
    EnumFieldGeometryV1::new(geometry(size, 8), &RefScan::References(offsets.to_vec())).unwrap()
}

#[test]
fn independent_pure_maxima_do_not_pad_the_shared_region_before_reference_slots() {
    let (value, scan) = EnumStorageGeometryV1::tagged(
        TARGET.data_layout(),
        &[vec![pure(16, 16)], vec![pure(8, 8); 3], vec![refs(8, &[0])]],
    )
    .unwrap();
    assert_eq!(scan, RefScan::References(vec![40]));
    assert_eq!(value.storage(), geometry(48, 16));
    assert_eq!(
        (
            value.tag_layout().offset(),
            value.tag_layout().byte_size(),
            value.tag_layout().alignment().get()
        ),
        (0, 8, 8)
    );
    assert_eq!(
        (
            value.pure_region().offset(),
            value.pure_region().byte_size(),
            value.pure_region().alignment().get()
        ),
        (16, 24, 16)
    );
    assert_eq!(value.variants()[0].storage(), geometry(16, 16));
    assert_eq!(value.variants()[1].storage(), geometry(24, 8));
    assert_eq!(value.variants()[2].fields()[0].offset(), 40);
    assert!(matches!(
        value.variants()[0].slot(),
        EnumVariantSlotV1::SharedPure(_)
    ));
    assert!(matches!(
        value.variants()[2].slot(),
        EnumVariantSlotV1::RefBearing(_)
    ));
}

#[test]
fn zero_sized_fields_are_elided_in_pure_and_ref_bearing_variants() {
    let with_refs = vec![pure(0, 16), refs(8, &[0]), pure(0, 1)];
    let (value, scan) = EnumStorageGeometryV1::tagged(
        TARGET.data_layout(),
        &[
            vec![pure(1, 1), pure(0, 16), pure(8, 8)],
            with_refs.clone(),
            with_refs,
        ],
    )
    .unwrap();
    assert_eq!(scan, RefScan::References(vec![32]));
    let offsets = value
        .variants()
        .iter()
        .map(|variant| {
            variant
                .fields()
                .iter()
                .map(|field| field.offset())
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    assert_eq!(
        offsets,
        vec![vec![16, 0, 24], vec![0, 32, 0], vec![0, 32, 0]]
    );
    assert_eq!(value.storage(), geometry(48, 16));
    assert_eq!(value.variants()[1].fields()[0].access_alignment().get(), 16);
}

#[test]
fn empty_variants_keep_the_tag_and_do_not_allocate_payload_bytes() {
    let (value, _) =
        EnumStorageGeometryV1::tagged(TARGET.data_layout(), &[vec![], vec![pure(0, 16)]]).unwrap();
    assert_eq!(value.storage(), geometry(16, 16));
    assert_eq!(value.pure_region().offset(), 16);
    assert_eq!(value.pure_region().byte_size(), 0);
    assert_eq!(value.variants()[1].fields()[0].offset(), 0);
    assert_eq!(
        EnumStorageGeometryV1::tagged(TARGET.data_layout(), &[])
            .unwrap()
            .0
            .storage(),
        geometry(8, 8)
    );
}

#[test]
fn tagged_geometry_propagates_extent_overflow() {
    let huge = vec![pure(u64::MAX, 1)];
    assert!(matches!(
        EnumStorageGeometryV1::tagged(TARGET.data_layout(), &[huge]),
        Err(EnumStorageGeometryErrorV1::Shape(
            TypeInstanceShapeError::SizeOverflow
        ))
    ));
}

#[test]
fn reordered_fields_share_one_region_and_keep_logical_field_offsets() {
    let (value, scan) = EnumStorageGeometryV1::tagged(
        TARGET.data_layout(),
        &[
            vec![refs(8, &[0]), pure(4, 4)],
            vec![pure(4, 4), refs(8, &[0])],
        ],
    )
    .unwrap();
    assert_eq!(value.storage(), geometry(24, 8));
    assert_eq!(scan, RefScan::References(vec![8]));
    let offsets = |v: usize| {
        value.variants()[v]
            .fields()
            .iter()
            .map(|f| f.offset())
            .collect::<Vec<_>>()
    };
    assert_eq!(offsets(0), [8, 16]);
    assert_eq!(offsets(1), [16, 8]);
}

#[test]
fn embedded_scalar_and_reference_words_with_conflicting_offsets_stay_disjoint() {
    let (value, scan) = EnumStorageGeometryV1::tagged(
        TARGET.data_layout(),
        &[vec![refs(16, &[0])], vec![refs(16, &[8])]],
    )
    .unwrap();
    assert_eq!(value.storage(), geometry(40, 8));
    assert_eq!(scan, RefScan::References(vec![8, 32]));
}

#[test]
fn a_shorter_payload_shares_the_pointer_word_of_an_interface() {
    let (value, scan) = EnumStorageGeometryV1::tagged(
        TARGET.data_layout(),
        &[vec![refs(8, &[0])], vec![refs(16, &[0])], vec![pure(8, 8)]],
    )
    .unwrap();
    assert_eq!(value.storage(), geometry(32, 8));
    assert_eq!(scan, RefScan::References(vec![16]));
    for (v, size) in value.variants()[..2].iter().zip([8, 16]) {
        assert_eq!(v.slot().region().offset(), 16);
        assert_eq!(v.slot().region().byte_size(), size);
    }
}

#[test]
fn sharing_a_short_prefix_does_not_hide_conflicts_in_two_longer_variants() {
    let (value, scan) = EnumStorageGeometryV1::tagged(
        TARGET.data_layout(),
        &[
            vec![refs(8, &[0])],
            vec![refs(16, &[0, 8])],
            vec![refs(16, &[0])],
        ],
    )
    .unwrap();
    assert_eq!(value.storage(), geometry(40, 8));
    assert_eq!(scan, RefScan::References(vec![8, 16, 24]));
    let offsets: Vec<_> = value
        .variants()
        .iter()
        .map(|v| v.slot().region().offset())
        .collect();
    assert_eq!(offsets, [8, 8, 24]);
}
