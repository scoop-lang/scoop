//! Concrete values before a storage representation or calling convention is chosen.

use crate::{
    EnumDefId, IntegerKind, LirType, MachineScalarKind, ScalarRepresentationKindV1, StructDefId,
};
use la_arena::Idx;
use scoop_identity::{CAbiCallMode, ContextStorageRole, ContextStorageType, PersistentExactTypeId};

pub type ValueSignatureId = Idx<ValueSignature>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ValueSignature<V = ValueShape> {
    pub receiver: Option<V>,
    pub parameters: Vec<V>,
    pub result: V,
    pub is_suspend: bool,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum FunctionValueMode {
    Closure,
    Static(CAbiCallMode),
}

/// Nominal references stop at the exact type. Struct and enum ids refer to
/// the module's ordered fields and variants, including the nullable niche.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum ValueShape {
    Unit,
    Scalar(ScalarRepresentationKindV1),
    MachineScalar(MachineScalarKind),
    Context(ContextStorageType),
    String,
    Any,
    Class(PersistentExactTypeId),
    Interface(PersistentExactTypeId),
    Struct(StructDefId),
    IntegralEnum(EnumDefId, IntegerKind),
    Enum(EnumDefId),
    Tuple(Vec<ValueShape>),
    Pointer(Box<ValueShape>),
    Function {
        signature: ValueSignatureId,
        mode: FunctionValueMode,
    },
    /// A runtime carrier or an already laid-out physical field.
    Physical(LirType),
}

impl ScalarRepresentationKindV1 {
    pub fn lir_type(self) -> LirType {
        match self {
            Self::Boolean => LirType::I1,
            Self::Integer(kind) => kind.scalar_type(),
            Self::Char => LirType::I32,
            Self::Float(kind) => LirType::floating(kind),
        }
    }
}

impl ValueShape {
    pub fn native_type(&self) -> LirType {
        match self {
            Self::Unit => LirType::Aggregate(Vec::new()),
            Self::Scalar(kind) => kind.lir_type(),
            Self::MachineScalar(kind) => LirType::MachineScalar(*kind),
            Self::Context(storage) => match storage.role {
                ContextStorageRole::Task
                | ContextStorageRole::Node
                | ContextStorageRole::Binding => crate::MANAGED_PTR,
                ContextStorageRole::Mark => {
                    LirType::Aggregate(vec![crate::MANAGED_PTR, crate::MANAGED_PTR])
                }
                ContextStorageRole::SwitchGuard => LirType::Aggregate(vec![crate::MANAGED_PTR]),
            },
            Self::String
            | Self::Any
            | Self::Class(_)
            | Self::Function {
                mode: FunctionValueMode::Closure,
                ..
            } => crate::MANAGED_PTR,
            Self::Interface(_) => LirType::Interface,
            Self::Struct(id) => LirType::Struct(*id),
            Self::IntegralEnum(id, _) | Self::Enum(id) => LirType::Enum(*id),
            Self::Tuple(fields) => {
                LirType::Aggregate(fields.iter().map(Self::native_type).collect())
            }
            Self::Pointer(_) => crate::RAW_PTR,
            Self::Function {
                mode: FunctionValueMode::Static(_),
                ..
            } => crate::CODE_PTR,
            Self::Physical(ty) => ty.clone(),
        }
    }
}
