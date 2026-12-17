//! Typed byte storage. Native collectors additionally consume a reference scan.
use crate::{LirType, RefScan};
use std::num::NonZeroU64;

static EMPTY_REF_SCAN: RefScan = RefScan::None;

/// Failure to construct one of the checked byte layouts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ByteLayoutError {
    ZeroSize,
    ZeroAlignment,
    AlignmentNotPowerOfTwo(u64),
}

/// Failure to bind an exact LIR storage type to a value or address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValueBindingError {
    VoidStorageType,
    InvalidInterfaceLayout,
    InvalidCoercion,
    StorageTypeMismatch { expected: LirType, actual: LirType },
}

/// A value can be physically elided while retaining its logical type and alignment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StorageLayout<T = ByteValue> {
    ZeroSized(ZeroSizedValue),
    NonZero(T),
}

fn checked_alignment(alignment: u64) -> Result<NonZeroU64, ByteLayoutError> {
    let alignment = NonZeroU64::new(alignment).ok_or(ByteLayoutError::ZeroAlignment)?;
    if alignment.get().is_power_of_two() {
        Ok(alignment)
    } else {
        Err(ByteLayoutError::AlignmentNotPowerOfTwo(alignment.get()))
    }
}

/// Checked layout of an exact zero-sized Scoop value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZeroSizedLayout {
    alignment: NonZeroU64,
}

impl ZeroSizedLayout {
    pub fn new(alignment: u64) -> Result<Self, ByteLayoutError> {
        Ok(Self {
            alignment: checked_alignment(alignment)?,
        })
    }

    pub const fn size(self) -> u64 {
        0
    }

    pub const fn alignment(self) -> NonZeroU64 {
        self.alignment
    }
}

/// Checked layout of an exact non-zero-sized Scoop value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NonZeroLayout {
    size: NonZeroU64,
    alignment: NonZeroU64,
}

impl NonZeroLayout {
    pub fn new(size: u64, alignment: u64) -> Result<Self, ByteLayoutError> {
        Ok(Self {
            size: NonZeroU64::new(size).ok_or(ByteLayoutError::ZeroSize)?,
            alignment: checked_alignment(alignment)?,
        })
    }

    pub const fn size(self) -> NonZeroU64 {
        self.size
    }

    pub const fn alignment(self) -> NonZeroU64 {
        self.alignment
    }
}

/// A logical Scoop value that occupies no physical storage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZeroSizedValue {
    storage_type: LirType,
    layout: ZeroSizedLayout,
}

impl ZeroSizedValue {
    pub fn new(storage_type: LirType, layout: ZeroSizedLayout) -> Result<Self, ValueBindingError> {
        if storage_type == LirType::Void {
            return Err(ValueBindingError::VoidStorageType);
        }
        Ok(Self {
            storage_type,
            layout,
        })
    }

    pub const fn storage_type(&self) -> &LirType {
        &self.storage_type
    }

    pub const fn layout(&self) -> ZeroSizedLayout {
        self.layout
    }

    pub fn scan(&self) -> &'static RefScan {
        &EMPTY_REF_SCAN
    }
}

/// Non-empty addressable storage, independent of any calling convention.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ByteValue {
    storage_type: LirType,
    layout: NonZeroLayout,
}

impl ByteValue {
    pub fn new(storage_type: LirType, layout: NonZeroLayout) -> Result<Self, ValueBindingError> {
        if storage_type == LirType::Void {
            return Err(ValueBindingError::VoidStorageType);
        }
        Ok(Self {
            storage_type,
            layout,
        })
    }

    pub const fn storage_type(&self) -> &LirType {
        &self.storage_type
    }

    pub const fn layout(&self) -> NonZeroLayout {
        self.layout
    }
}

/// A native place or call operand carries the scan for its precise byte storage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeValue {
    bytes: ByteValue,
    scan: RefScan,
}

impl NativeValue {
    pub fn new(
        storage_type: LirType,
        layout: NonZeroLayout,
        scan: RefScan,
    ) -> Result<Self, ValueBindingError> {
        Ok(Self::from_bytes(
            ByteValue::new(storage_type, layout)?,
            scan,
        ))
    }

    pub fn from_bytes(bytes: ByteValue, scan: RefScan) -> Self {
        Self { bytes, scan }
    }

    pub const fn bytes(&self) -> &ByteValue {
        &self.bytes
    }

    pub fn into_bytes(self) -> ByteValue {
        self.bytes
    }

    pub const fn storage_type(&self) -> &LirType {
        self.bytes.storage_type()
    }

    pub const fn layout(&self) -> NonZeroLayout {
        self.bytes.layout()
    }

    pub const fn scan(&self) -> &RefScan {
        &self.scan
    }
}
