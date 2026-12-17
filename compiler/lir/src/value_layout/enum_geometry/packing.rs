use super::*;

struct Payload {
    storage: StorageGeometryV1,
    fields: Vec<StoragePlacementV1>,
    references: Vec<u64>,
}

impl Payload {
    fn new(
        target: &'static crate::TargetDataLayout,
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
        references.sort_unstable();
        Ok(Self {
            storage: cursor.finish()?,
            fields: positions,
            references,
        })
    }
}

/// Reference words must agree throughout the occupied prefix. A shorter variant
/// leaves the tail of the zero-initialized enum untouched.
struct ReferenceSlot<'a> {
    size: u64,
    align: NonZeroPow2,
    references: &'a [u64],
}

impl<'a> ReferenceSlot<'a> {
    fn admits(&self, payload: &Payload) -> bool {
        let overlap = self.size.min(payload.storage.size());
        let a = self.references.partition_point(|&offset| offset < overlap);
        let b = payload
            .references
            .partition_point(|&offset| offset < overlap);
        self.references[..a] == payload.references[..b]
    }

    fn include(&mut self, payload: &'a Payload) {
        self.align = self.align.max(payload.storage.alignment());
        if self.size < payload.storage.size() {
            self.size = payload.storage.size();
            self.references = &payload.references;
        }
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
    target: &'static crate::TargetDataLayout,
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
    let tag = match inputs.len() {
        0 => BackendScalarKind::I64,
        _ if inputs.iter().any(|fields| !fields.is_empty()) => BackendScalarKind::I64,
        1..=256 => BackendScalarKind::I8,
        257..=65536 => BackendScalarKind::I16,
        count if u32::try_from(count - 1).is_ok() => BackendScalarKind::I32,
        _ => BackendScalarKind::I64,
    };
    let tag = target.scalar_layout(tag);
    let mut cursor = StorageLayoutCursorV1::new(target, StoragePlacementPolicyV1::Ordinary)?;
    let tag_layout = region(
        &mut cursor,
        tag.size_bytes(),
        NonZeroPow2::new(tag.alignment_bytes())?,
    )?;
    let pure_region = region(&mut cursor, pure_size, pure_align)?;
    let mut groups: Vec<ReferenceSlot<'_>> = Vec::new();
    let mut owners = Vec::with_capacity(payloads.len());
    for payload in &payloads {
        if payload.references.is_empty() {
            owners.push(None);
            continue;
        }
        let index = if let Some(i) = groups.iter().position(|group| group.admits(payload)) {
            groups[i].include(payload);
            i
        } else {
            groups.push(ReferenceSlot {
                size: payload.storage.size(),
                align: payload.storage.alignment(),
                references: &payload.references,
            });
            groups.len() - 1
        };
        owners.push(Some(index));
    }
    let mut starts = Vec::with_capacity(groups.len());
    let mut references = Vec::new();
    for group in groups {
        let start = region(&mut cursor, group.size, group.align)?.offset();
        starts.push(start);
        for &offset in group.references {
            references.push(
                start
                    .checked_add(offset)
                    .ok_or(TypeInstanceShapeError::ScanOffsetOverflow)?,
            );
        }
    }
    let mut variants = reserve(inputs.len(), &WirePath::root())?;
    for ((mut payload, input), owner) in payloads.into_iter().zip(inputs).zip(owners) {
        let storage = payload.storage;
        let slot = match owner {
            Some(group) => EnumVariantSlotV1::RefBearing(EnumStorageRegionV1 {
                offset: starts[group],
                byte_size: storage.size(),
                alignment: storage.alignment(),
            }),
            None => EnumVariantSlotV1::SharedPure(pure_region),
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
