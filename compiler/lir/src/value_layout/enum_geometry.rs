//! Target-qualified tagged-enum geometry shared by local construction and
//! cross-Cone replay. Every shared region has a fixed managed-reference map.

use scoop_wire::{WireError, WirePath};

mod packing;

use super::{
    NonZeroPow2, StorageGeometryV1, StorageLayoutCursorV1, StoragePlacementPolicyV1,
    StoragePlacementV1,
};
use crate::{BackendScalarKind, LirTargetProfile, RefScan, TypeInstanceShapeError};

#[derive(Clone, Debug)]
pub struct EnumFieldGeometryV1 {
    storage: StorageGeometryV1,
    references: Vec<u64>,
}

impl EnumFieldGeometryV1 {
    pub fn new(
        storage: StorageGeometryV1,
        scan: &RefScan,
    ) -> Result<Self, EnumStorageGeometryErrorV1> {
        let references = match scan {
            RefScan::None => Vec::new(),
            RefScan::References(offsets) => offsets.clone(),
            // Inline value scans are normalized before field placement. Variable
            // array scans belong to heap objects, never to an inline payload.
            RefScan::Array { .. } | RefScan::Sequence(_) => {
                return Err(EnumStorageGeometryErrorV1::VariableScan);
            }
        };
        Ok(Self {
            storage,
            references,
        })
    }

    fn order_key(&self) -> (std::cmp::Reverse<NonZeroPow2>, bool) {
        (
            std::cmp::Reverse(self.storage.alignment()),
            self.references.is_empty(),
        )
    }
}

/// A reserved region need not have a size divisible by its alignment: the
/// shared pure region combines independent maximum size and alignment.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EnumStorageRegionV1 {
    pub(crate) offset: u64,
    pub(crate) byte_size: u64,
    pub(crate) alignment: NonZeroPow2,
}
impl EnumStorageRegionV1 {
    pub const fn offset(self) -> u64 {
        self.offset
    }
    pub const fn byte_size(self) -> u64 {
        self.byte_size
    }
    pub const fn alignment(self) -> NonZeroPow2 {
        self.alignment
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EnumVariantSlotV1 {
    /// The complete maximum-sized shared region, not this variant's size.
    SharedPure(EnumStorageRegionV1),
    /// This variant’s occupied extent at the shared physical slot start.
    RefBearing(EnumStorageRegionV1),
}
impl EnumVariantSlotV1 {
    pub const fn region(self) -> EnumStorageRegionV1 {
        match self {
            Self::SharedPure(region) | Self::RefBearing(region) => region,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EnumVariantStorageGeometryV1 {
    pub(crate) storage: StorageGeometryV1,
    pub(crate) fields: Vec<StoragePlacementV1>,
    pub(crate) slot: EnumVariantSlotV1,
}
impl EnumVariantStorageGeometryV1 {
    /// Natural variant geometry, also used for the variant's wire slot size.
    pub const fn storage(&self) -> StorageGeometryV1 {
        self.storage
    }
    /// Stored offsets are enum-relative. Every zero-sized field has offset 0.
    pub fn fields(&self) -> &[StoragePlacementV1] {
        &self.fields
    }
    pub const fn slot(&self) -> EnumVariantSlotV1 {
        self.slot
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EnumStorageGeometryV1 {
    pub(crate) storage: StorageGeometryV1,
    pub(crate) tag_layout: EnumStorageRegionV1,
    pub(crate) pure_region: EnumStorageRegionV1,
    pub(crate) variants: Vec<EnumVariantStorageGeometryV1>,
}
impl EnumStorageGeometryV1 {
    pub fn tagged(
        target: LirTargetProfile,
        inputs: &[Vec<EnumFieldGeometryV1>],
    ) -> Result<(Self, RefScan), EnumStorageGeometryErrorV1> {
        let declared = packing::layout(target, inputs, false);
        if inputs
            .iter()
            .all(|fields| fields.is_sorted_by_key(EnumFieldGeometryV1::order_key))
        {
            return declared;
        }
        let reordered = packing::layout(target, inputs, true);
        match (declared, reordered) {
            (Ok(original), Ok(compact)) if compact.0.storage.size() < original.0.storage.size() => {
                Ok(compact)
            }
            (Ok(original), _) => Ok(original),
            (Err(_), Ok(compact)) => Ok(compact),
            (Err(error), Err(_)) => Err(error),
        }
    }

    pub const fn storage(&self) -> StorageGeometryV1 {
        self.storage
    }
    pub const fn tag_layout(&self) -> EnumStorageRegionV1 {
        self.tag_layout
    }
    pub const fn pure_region(&self) -> EnumStorageRegionV1 {
        self.pure_region
    }
    pub fn variants(&self) -> &[EnumVariantStorageGeometryV1] {
        &self.variants
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EnumStorageGeometryErrorV1 {
    Shape(TypeInstanceShapeError),
    Resource(WireError),
    VariableScan,
}
impl From<TypeInstanceShapeError> for EnumStorageGeometryErrorV1 {
    fn from(error: TypeInstanceShapeError) -> Self {
        Self::Shape(error)
    }
}
impl From<WireError> for EnumStorageGeometryErrorV1 {
    fn from(error: WireError) -> Self {
        Self::Resource(error)
    }
}
impl std::fmt::Display for EnumStorageGeometryErrorV1 {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "tagged enum storage geometry: {self:?}")
    }
}
impl std::error::Error for EnumStorageGeometryErrorV1 {}

fn reserve<T>(count: usize, path: &WirePath) -> Result<Vec<T>, WireError> {
    let mut values = Vec::new();
    scoop_wire::allocation::try_reserve(&mut values, count, path)?;
    Ok(values)
}

#[cfg(test)]
mod tests;
