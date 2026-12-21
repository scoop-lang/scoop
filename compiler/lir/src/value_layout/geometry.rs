//! Checked placement geometry for representation construction. This carries
//! no scan, exact-type, C-FFI predicate, or exported-layout authority.

use crate::{LirCLayoutContract, TargetDataLayout, TypeInstanceShapeError};

use super::NonZeroPow2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StorageGeometryV1 {
    target: &'static TargetDataLayout,
    size: u64,
    alignment: NonZeroPow2,
}

impl StorageGeometryV1 {
    pub fn new(
        target: &'static TargetDataLayout,
        size: u64,
        alignment: u64,
    ) -> Result<Self, TypeInstanceShapeError> {
        let alignment = NonZeroPow2::new(alignment)?;
        require_extent(target, size)?;
        if !size.is_multiple_of(alignment.get()) {
            return Err(TypeInstanceShapeError::UnalignedInlineSize);
        }
        Ok(Self {
            target,
            size,
            alignment,
        })
    }

    pub const fn size(self) -> u64 {
        self.size
    }
    pub const fn data_layout(self) -> &'static TargetDataLayout {
        self.target
    }
    pub const fn alignment(self) -> NonZeroPow2 {
        self.alignment
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StoragePlacementPolicyV1 {
    Ordinary,
    CLayout(LirCLayoutContract),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StoragePlacementV1 {
    pub(crate) offset: u64,
    pub(crate) access_alignment: NonZeroPow2,
}

impl StoragePlacementV1 {
    pub const fn offset(self) -> u64 {
        self.offset
    }
    pub const fn access_alignment(self) -> NonZeroPow2 {
        self.access_alignment
    }
}

/// The single checked cursor used for ordinary and packed aggregate fields.
/// A class caller supplies its complete base extent through `with_prefix`.
pub struct StorageLayoutCursorV1 {
    target: &'static TargetDataLayout,
    cursor: u64,
    alignment: NonZeroPow2,
    policy: StoragePlacementPolicyV1,
}

impl StorageLayoutCursorV1 {
    pub fn new(
        target: &'static TargetDataLayout,
        policy: StoragePlacementPolicyV1,
    ) -> Result<Self, TypeInstanceShapeError> {
        let aligned = match policy {
            StoragePlacementPolicyV1::Ordinary => 1,
            StoragePlacementPolicyV1::CLayout(contract) => contract.aligned.bytes().unwrap_or(1),
        };
        let alignment = NonZeroPow2::new(aligned)?;
        Ok(Self {
            target,
            cursor: 0,
            alignment,
            policy,
        })
    }

    pub fn with_prefix(prefix: StorageGeometryV1) -> Self {
        Self {
            target: prefix.target,
            cursor: prefix.size,
            alignment: prefix.alignment,
            policy: StoragePlacementPolicyV1::Ordinary,
        }
    }

    pub fn push(
        &mut self,
        field: StorageGeometryV1,
    ) -> Result<StoragePlacementV1, TypeInstanceShapeError> {
        if field.target != self.target {
            return Err(TypeInstanceShapeError::StorageTargetMismatch);
        }
        let access_alignment = match self.policy {
            StoragePlacementPolicyV1::Ordinary => field.alignment,
            StoragePlacementPolicyV1::CLayout(contract) => {
                if field.size == 0 {
                    return Err(TypeInstanceShapeError::ZeroInlineSize);
                }
                match contract.packed.bytes() {
                    None => field.alignment,
                    Some(packed) => field.alignment.min(NonZeroPow2::new(packed)?),
                }
            }
        };
        let alignment = self.alignment.max(access_alignment);
        if field.size == 0 {
            self.alignment = alignment;
            return Ok(StoragePlacementV1 {
                offset: 0,
                access_alignment,
            });
        }
        self.reserve_region(field.size, access_alignment)
    }

    /// Reserve an enum region whose maximum payload size is not independently
    /// tail-padded. Unlike a logical ZST field, an empty region retains its
    /// aligned position after the tag or preceding regions.
    pub fn reserve_region(
        &mut self,
        size: u64,
        access_alignment: NonZeroPow2,
    ) -> Result<StoragePlacementV1, TypeInstanceShapeError> {
        let alignment = self.alignment.max(access_alignment);
        let offset = access_alignment.align_up(self.cursor)?;
        let cursor = offset
            .checked_add(size)
            .ok_or(TypeInstanceShapeError::SizeOverflow)?;
        require_extent(self.target, cursor)?;
        self.cursor = cursor;
        self.alignment = alignment;
        Ok(StoragePlacementV1 {
            offset,
            access_alignment,
        })
    }

    pub fn finish(self) -> Result<StorageGeometryV1, TypeInstanceShapeError> {
        StorageGeometryV1::new(
            self.target,
            self.alignment.align_up(self.cursor)?,
            self.alignment.get(),
        )
    }
}

fn require_extent(target: &TargetDataLayout, size: u64) -> Result<(), TypeInstanceShapeError> {
    if size > target.maximum_byte_extent() {
        return Err(TypeInstanceShapeError::SizeOverflow);
    }
    Ok(())
}

/// Native interface slots are ordinary pointer fields. Scanning and
/// argument passing consume their positions after storage placement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeInterfaceLayout {
    pub storage: StorageGeometryV1,
    pub table_offset: u64,
}

impl crate::LirTargetProfile {
    pub fn interface_layout(self) -> NativeInterfaceLayout {
        let (storage, table_offset) = self.scalar_pair(
            self.managed_pointer_layout(),
            self.metadata_pointer_layout(),
        );
        NativeInterfaceLayout {
            storage,
            table_offset,
        }
    }

    /// A directory entry stores the interface descriptor and its table.
    /// Neither slot contains a managed object reference.
    pub fn interface_table_offset(self, entry: usize) -> u64 {
        let metadata = self.metadata_pointer_layout();
        let (record, table) = self.scalar_pair(metadata, metadata);
        entry as u64 * record.size() + table
    }

    pub fn dispatch_slot_stride(self) -> std::num::NonZeroU64 {
        std::num::NonZeroU64::new(self.code_pointer().layout().size_bytes())
            .expect("a code pointer occupies a slot")
    }

    fn object_header_fields(self) -> (StorageGeometryV1, u64) {
        self.scalar_pair(
            self.metadata_pointer_layout(),
            self.scalar_layout(crate::BackendScalarKind::I64),
        )
    }

    pub fn object_header_layout(self) -> StorageGeometryV1 {
        self.object_header_fields().0
    }

    pub fn object_gc_word_offset(self) -> u64 {
        self.object_header_fields().1
    }

    fn scalar_pair(
        self,
        first: crate::ScalarLayout,
        second: crate::ScalarLayout,
    ) -> (StorageGeometryV1, u64) {
        let data = self.data_layout();
        let slot = |field: crate::ScalarLayout| {
            StorageGeometryV1::new(data, field.size_bytes(), field.alignment_bytes())
                .expect("valid native scalar")
        };
        let mut cursor =
            StorageLayoutCursorV1::new(data, crate::StoragePlacementPolicyV1::Ordinary)
                .expect("ordinary aggregate");
        cursor.push(slot(first)).expect("first scalar fits");
        let offset = cursor
            .push(slot(second))
            .expect("second scalar fits")
            .offset();
        (
            cursor
                .finish()
                .expect("two native scalars fit their data layout"),
            offset,
        )
    }
}

#[cfg(test)]
mod tests;
