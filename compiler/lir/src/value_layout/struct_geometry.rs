use super::*;

/// Index maps are empty for the common declaration-ordered representation.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct StructFieldOrder {
    by_physical: Vec<usize>,
    by_declaration: Vec<usize>,
}

impl StructFieldOrder {
    fn from_physical(indices: Vec<usize>) -> Self {
        if indices.iter().copied().eq(0..indices.len()) {
            return Self::default();
        }
        let mut by_declaration = vec![0; indices.len()];
        for (physical, &declared) in indices.iter().enumerate() {
            by_declaration[declared] = physical;
        }
        Self {
            by_physical: indices,
            by_declaration,
        }
    }

    pub fn physical_index(&self, declared: usize) -> usize {
        if self.by_declaration.is_empty() {
            declared
        } else {
            self.by_declaration[declared]
        }
    }

    pub fn physical_fields<'a, T>(
        &'a self,
        fields: &'a [T],
    ) -> impl Iterator<Item = (usize, &'a T)> {
        (0..fields.len()).map(move |physical| {
            let declared = if self.by_physical.is_empty() {
                physical
            } else {
                self.by_physical[physical]
            };
            (declared, &fields[declared])
        })
    }
}

/// Field placements are indexed by declaration, independently of storage order.
pub struct DeclaredStructGeometry {
    pub fields: Vec<StoragePlacementV1>,
    pub storage: StorageGeometryV1,
    pub order: StructFieldOrder,
}

impl DeclaredStructGeometry {
    pub fn new(
        target: &'static crate::TargetDataLayout,
        policy: StoragePlacementPolicyV1,
        fields: &[StorageGeometryV1],
    ) -> Result<Self, TypeInstanceShapeError> {
        let mut cursor = StorageLayoutCursorV1::new(target, policy)?;
        let mut placed = fields
            .iter()
            .map(|field| cursor.push(*field))
            .collect::<Result<Vec<_>, _>>()?;
        let mut storage = cursor.finish()?;
        let mut order = StructFieldOrder::default();
        if policy == StoragePlacementPolicyV1::Ordinary && fields.len() > 1 {
            let payload: u64 = fields.iter().map(|field| field.size()).sum();
            // With power-of-two alignments, decreasing alignment packs the
            // payload without internal padding. Tail padding alone cannot shrink.
            let shrink = storage.size() - payload >= storage.alignment().get();
            let has_empty = fields.iter().any(|field| field.size() == 0);
            if shrink || has_empty {
                let mut physical: Vec<_> = (0..fields.len()).collect();
                if shrink {
                    physical.sort_by_key(|&i| std::cmp::Reverse(fields[i].alignment()));
                    let mut cursor = StorageLayoutCursorV1::new(target, policy)?;
                    for &i in &physical {
                        placed[i] = cursor.push(fields[i])?;
                    }
                    storage = cursor.finish()?;
                }
                if has_empty {
                    // Their canonical offset is zero even if declared after a stored field.
                    physical.sort_by_key(|&i| fields[i].size() != 0);
                }
                order = StructFieldOrder::from_physical(physical);
            }
        }
        Ok(Self {
            fields: placed,
            storage,
            order,
        })
    }
}
