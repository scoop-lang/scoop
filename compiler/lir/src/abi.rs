use crate::{NativeValue, NonZeroLayout, ValueBindingError, ZeroSizedValue};

use super::{
    AbiPart, CallingConvention, EnumDefId, EnumDefs, EnumRepr, LirType, LocalId, RefScan,
    ScoopAbiValueShape, Value,
};

mod planning;
pub use planning::*;

mod storage_signature;
pub use storage_signature::{AbiStorageReturn, AbiStorageSignature};

mod direct;
pub use direct::{AbiDirectParts, AbiDirectValue};
mod aggregate;
pub use aggregate::{AbiAggregateLayout, AbiScalarLeaf, AbiValuePosition};

/// Failure to derive the physical Scoop ABI shape of a stored LIR value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScoopAbiClassificationError {
    EngineReference,
    VoidStorageType,
    InvalidEnumDefinition(EnumDefId),
}

/// Return the target-independent scalar/aggregate shape consumed by the
/// closed Scoop ABI classifier. Zero-sized values use the same shape even
/// though their physical parameter is elided.
pub fn scoop_abi_value_shape(
    enums: &EnumDefs,
    ty: &LirType,
) -> Result<ScoopAbiValueShape, ScoopAbiClassificationError> {
    let shape = match ty {
        LirType::EngineRef(_) | LirType::WasmRecord(_) => {
            return Err(ScoopAbiClassificationError::EngineReference);
        }
        LirType::I1
        | LirType::I8
        | LirType::I16
        | LirType::I32
        | LirType::F32
        | LirType::F64
        | LirType::I64
        | LirType::MachineScalar(_)
        | LirType::Ptr(_) => ScoopAbiValueShape::Scalar,
        LirType::Interface => ScoopAbiValueShape::Interface,
        LirType::Enum(id) => {
            let definition = enums
                .get(*id)
                .ok_or(ScoopAbiClassificationError::InvalidEnumDefinition(*id))?;
            match definition.repr {
                EnumRepr::Niche {
                    kind: crate::NullNicheKind::Interface,
                    ..
                } => ScoopAbiValueShape::Interface,
                EnumRepr::Niche { .. } | EnumRepr::Integral { .. } => ScoopAbiValueShape::Scalar,
                EnumRepr::Tagged { .. } => ScoopAbiValueShape::Aggregate,
            }
        }
        LirType::Aggregate(_) | LirType::Struct(_) | LirType::ExceptionRecord => {
            ScoopAbiValueShape::Aggregate
        }
        LirType::Void => return Err(ScoopAbiClassificationError::VoidStorageType),
    };
    Ok(shape)
}

/// Exact typed local storage used to pass one indirect Scoop ABI argument.
///
/// Construction checks the local's declared storage type against the ABI
/// value whose address the call signature requires. The private local id
/// prevents later stages from pairing an unrelated slot with that signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AbiArgumentStorage(LocalId);

impl AbiArgumentStorage {
    pub fn new(
        local: LocalId,
        local_storage_type: &LirType,
        expected: &NativeValue,
    ) -> Result<Self, ValueBindingError> {
        if local_storage_type == expected.storage_type() {
            Ok(Self(local))
        } else {
            Err(ValueBindingError::StorageTypeMismatch {
                expected: expected.storage_type().clone(),
                actual: local_storage_type.clone(),
            })
        }
    }

    pub const fn local(self) -> LocalId {
        self.0
    }
}

/// One logical call argument together with its selected physical convention.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AbiCallArgument {
    ElidedZst(Value),
    Direct(Value),
    Indirect(AbiArgumentStorage),
}

impl AbiCallArgument {
    pub const fn logical_value(self) -> Value {
        match self {
            Self::ElidedZst(value) | Self::Direct(value) => value,
            Self::Indirect(storage) => Value::Local(storage.local()),
        }
    }
}

/// Physical passing convention selected for one logical Scoop argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AbiArgument {
    ElidedZst(ZeroSizedValue),
    Direct(AbiDirectValue),
    Indirect(NativeValue, crate::IndirectPassing),
}

impl AbiArgument {
    pub const fn logical_storage_type(&self) -> &LirType {
        match self {
            Self::ElidedZst(value) => value.storage_type(),
            Self::Direct(value) => value.storage_type(),
            Self::Indirect(value, _) => value.storage_type(),
        }
    }

    pub fn scan(&self) -> &RefScan {
        match self {
            Self::ElidedZst(value) => value.scan(),
            Self::Direct(value) => value.scan(),
            Self::Indirect(value, _) => value.scan(),
        }
    }

    pub const fn physical_value(&self) -> Option<&NativeValue> {
        match self {
            Self::ElidedZst(_) => None,
            Self::Direct(value) => Some(value.value()),
            Self::Indirect(value, _) => Some(value),
        }
    }

    pub const fn parameter_count(&self) -> usize {
        match self {
            Self::ElidedZst(_) => 0,
            Self::Direct(value) => value.parameter_count(),
            Self::Indirect(..) => 1,
        }
    }

    pub const fn is_elided(&self) -> bool {
        matches!(self, Self::ElidedZst(_))
    }

    pub const fn is_indirect(&self) -> bool {
        matches!(self, Self::Indirect(..))
    }
}

/// Physical return convention selected for one logical Scoop result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AbiReturn {
    UnitVoid,
    ElidedZst(ZeroSizedValue),
    Direct(AbiDirectValue),
    Indirect(NativeValue),
}

impl AbiReturn {
    pub const fn logical_storage_type(&self) -> Option<&LirType> {
        match self {
            Self::UnitVoid => None,
            Self::ElidedZst(value) => Some(value.storage_type()),
            Self::Direct(value) => Some(value.storage_type()),
            Self::Indirect(value) => Some(value.storage_type()),
        }
    }

    pub fn scan(&self) -> Option<&RefScan> {
        match self {
            Self::UnitVoid => None,
            Self::ElidedZst(value) => Some(value.scan()),
            Self::Direct(value) => Some(value.scan()),
            Self::Indirect(value) => Some(value.scan()),
        }
    }

    pub const fn physical_value(&self) -> Option<&NativeValue> {
        match self {
            Self::Direct(value) => Some(value.value()),
            Self::Indirect(value) => Some(value),
            Self::UnitVoid | Self::ElidedZst(_) => None,
        }
    }

    pub const fn is_indirect(&self) -> bool {
        matches!(self, Self::Indirect(_))
    }
}

mod signature;
pub use signature::{
    AbiArgumentLocation, AbiPhysicalParameter, AbiPhysicalParameterOrigin, ScoopAbiSignature,
};

#[cfg(test)]
mod tests;
