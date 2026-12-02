use std::collections::BTreeMap;

use super::*;

struct Payload {
    storage: StorageGeometryV1,
    fields: Vec<StoragePlacementV1>,
    references: Vec<u64>,
}

impl Payload {
    fn new(
        target: LirTargetProfile,
        fields: &[EnumFieldGeometryV1],
        reorder: bool,
    ) -> Result<Self, EnumStorageGeometryErrorV1> {
        let mut cursor = StorageLayoutCursorV1::new(target, StoragePlacementPolicyV1::Ordinary)?;
        let mut positions = fields
            .iter()
            .map(|field| StoragePlacementV1 {
                offset: 0,
                access_alignment: field.storage.alignment(),
            })
            .collect::<Vec<_>>();
        let mut references = Vec::new();
        let mut place = |index: usize| -> Result<(), EnumStorageGeometryErrorV1> {
            let field = &fields[index];
            let position = cursor.push(field.storage)?;
            for offset in &field.references {
                references.push(
                    position
                        .offset()
                        .checked_add(*offset)
                        .ok_or(TypeInstanceShapeError::ScanOffsetOverflow)?,
                );
            }
            positions[index] = position;
            Ok(())
        };
        if reorder && !fields.is_sorted_by_key(EnumFieldGeometryV1::order_key) {
            let mut order: Vec<_> = (0..fields.len()).collect();
            order.sort_by_key(|&i| fields[i].order_key());
            order.into_iter().try_for_each(place)?;
        } else {
            for index in 0..fields.len() {
                place(index)?;
            }
        }
        Ok(Self {
            storage: cursor.finish()?,
            fields: positions,
            references,
        })
    }
}

fn region(
    cursor: &mut StorageLayoutCursorV1,
    size: u64,
    alignment: NonZeroPow2,
) -> Result<EnumStorageRegionV1, TypeInstanceShapeError> {
    Ok(EnumStorageRegionV1 {
        offset: cursor.reserve_region(size, alignment)?.offset(),
        byte_size: size,
        alignment,
    })
}

pub(super) fn layout(
    target: LirTargetProfile,
    inputs: &[Vec<EnumFieldGeometryV1>],
    reorder: bool,
) -> Result<(EnumStorageGeometryV1, RefScan), EnumStorageGeometryErrorV1> {
    let mut payloads = reserve(inputs.len(), &WirePath::root())?;
    let mut pure_size = 0;
    let mut pure_align = NonZeroPow2::new(1)?;
    for fields in inputs {
        let payload = Payload::new(target, fields, reorder)?;
        if payload.references.is_empty() {
            pure_size = pure_size.max(payload.storage.size());
            pure_align = pure_align.max(payload.storage.alignment());
        }
        payloads.push(payload);
    }
    let tag = target.scalar_layout(BackendScalarKind::I64);
    let mut cursor = StorageLayoutCursorV1::new(target, StoragePlacementPolicyV1::Ordinary)?;
    let tag_layout = region(
        &mut cursor,
        tag.size_bytes(),
        NonZeroPow2::new(tag.alignment_bytes())?,
    )?;
    let pure_region = region(&mut cursor, pure_size, pure_align)?;
    let mut slots = BTreeMap::new();
    let mut references = Vec::new();
    let mut variants = reserve(inputs.len(), &WirePath::root())?;
    for (mut payload, input) in payloads.into_iter().zip(inputs) {
        let storage = payload.storage;
        let slot = if payload.references.is_empty() {
            EnumVariantSlotV1::SharedPure(pure_region)
        } else {
            let key = (storage.size(), storage.alignment(), payload.references);
            let slot = match slots.entry(key) {
                std::collections::btree_map::Entry::Occupied(entry) => *entry.get(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    let slot = region(&mut cursor, storage.size(), storage.alignment())?;
                    for offset in &entry.key().2 {
                        references.push(
                            slot.offset()
                                .checked_add(*offset)
                                .ok_or(TypeInstanceShapeError::ScanOffsetOverflow)?,
                        );
                    }
                    *entry.insert(slot)
                }
            };
            EnumVariantSlotV1::RefBearing(slot)
        };
        for (position, field) in payload.fields.iter_mut().zip(input) {
            if field.storage.size() != 0 {
                position.offset += slot.region().offset();
            }
        }
        variants.push(EnumVariantStorageGeometryV1 {
            storage,
            slot,
            fields: payload.fields,
        });
    }
    let scan = if references.is_empty() {
        RefScan::None
    } else {
        RefScan::References(references)
    };
    Ok((
        EnumStorageGeometryV1 {
            storage: cursor.finish()?,
            tag_layout,
            pure_region,
            variants,
        },
        scan,
    ))
}
