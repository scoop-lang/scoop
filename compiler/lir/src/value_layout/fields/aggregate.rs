use super::*;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AggregateStorageLayoutV1 {
    pub(crate) storage: ValueStorageLayoutV1,
    pub(crate) fields: Vec<PlacedFieldStorageV1>,
}

impl AggregateStorageLayoutV1 {
    /// Fields retain declaration identities while offsets follow the same
    /// concrete Scoop struct geometry as local lowering.
    pub fn ordinary(
        target: LirTargetProfile,
        fields: &[DeclaredFieldStorageV1<'_>],
    ) -> Result<Self, StorageReplayError> {
        let geometry = fields
            .iter()
            .map(|field| field_geometry(target, field))
            .collect::<Result<Vec<_>, _>>()?;
        let shape = DeclaredStructGeometry::new(
            target.data_layout(),
            StoragePlacementPolicyV1::Ordinary,
            &geometry,
        )
        .map_err(StorageReplayError::Shape)?;
        let mut seen = BTreeSet::new();
        let fields = fields
            .iter()
            .zip(shape.fields)
            .map(|(field, placement)| placed_field(field, placement, &mut seen))
            .collect::<Result<_, _>>()?;
        finish(
            target,
            Placement {
                fields,
                geometry: shape.storage,
            },
        )
    }

    pub const fn storage(&self) -> &ValueStorageLayoutV1 {
        &self.storage
    }
    pub fn fields(&self) -> &[PlacedFieldStorageV1] {
        &self.fields
    }
}

pub(super) struct Placement {
    pub(super) fields: Vec<PlacedFieldStorageV1>,
    pub(super) geometry: StorageGeometryV1,
}

pub(super) fn place(
    target: LirTargetProfile,
    fields: &[DeclaredFieldStorageV1<'_>],
    mut cursor: StorageLayoutCursorV1,
    mut seen: BTreeSet<PersistentFieldId>,
) -> Result<Placement, StorageReplayError> {
    let mut placed = Vec::with_capacity(fields.len());
    for field in fields {
        let geometry = field_geometry(target, field)?;
        let placement = cursor.push(geometry).map_err(StorageReplayError::Shape)?;
        placed.push(placed_field(field, placement, &mut seen)?);
    }
    Ok(Placement {
        fields: placed,
        geometry: cursor.finish().map_err(StorageReplayError::Shape)?,
    })
}

fn field_geometry(
    target: LirTargetProfile,
    field: &DeclaredFieldStorageV1<'_>,
) -> Result<StorageGeometryV1, StorageReplayError> {
    if field.layout.target != target {
        return Err(StorageReplayError::TargetMismatch);
    }
    StorageGeometryV1::new(
        target.data_layout(),
        field.layout.storage.byte_size(),
        field.layout.storage.alignment().get(),
    )
    .map_err(StorageReplayError::Shape)
}

fn placed_field(
    field: &DeclaredFieldStorageV1<'_>,
    placement: StoragePlacementV1,
    seen: &mut BTreeSet<PersistentFieldId>,
) -> Result<PlacedFieldStorageV1, StorageReplayError> {
    if !seen.insert(field.field) {
        return Err(StorageReplayError::DuplicateField(field.field));
    }
    let storage = match field.layout.nonzero_ref() {
        Some(layout) => FieldStorageV1(FieldBody::Stored {
            offset: ByteOffsetV1(placement.offset()),
            layout,
        }),
        None => FieldStorageV1(FieldBody::ElidedZst {
            exact: field.layout.exact(),
            alignment: field.layout.storage.alignment(),
        }),
    };
    Ok(PlacedFieldStorageV1 {
        field: field.field,
        storage,
        access_alignment: placement.access_alignment(),
    })
}

pub(super) fn finish(
    target: LirTargetProfile,
    placed: Placement,
) -> Result<AggregateStorageLayoutV1, StorageReplayError> {
    let size = placed.geometry.size();
    let alignment = placed.geometry.alignment().get();
    let storage = if size == 0 {
        ValueStorageLayoutV1::zero_sized(alignment)
    } else {
        let scan = field_scan(&placed.fields)?;
        ValueStorageLayoutV1::inline(target, size, alignment, scan)
    }
    .map_err(StorageReplayError::Shape)?;
    storage
        .validate_target(target)
        .map_err(StorageReplayError::Shape)?;
    Ok(AggregateStorageLayoutV1 {
        storage,
        fields: placed.fields,
    })
}

pub(super) fn field_scan(fields: &[PlacedFieldStorageV1]) -> Result<RefScan, StorageReplayError> {
    super::scans::field_scan(fields.iter().map(PlacedFieldStorageV1::storage))
}
