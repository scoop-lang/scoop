//! The data needed for an engine-managed heap and Wasm calls.

use la_arena::{Arena, Idx};
use scoop_identity::{PersistentCallableBodyId, PersistentExactTypeId, TargetProfileId};

use crate::{ByteValue, ModuleData, TargetDataLayout, TempId, Value};

/// Linear addresses and static function indices have separate domains.
/// A heap reference belongs to neither of them.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct GcTarget {
    pub id: TargetProfileId,
    pub canonical: &'static str,
    pub arch: &'static str,
    pub os: &'static str,
    pub environment: &'static str,
    pub layout: &'static TargetDataLayout,
}

pub type HeapTypeId = Idx<HeapType>;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct HeapRef<H = HeapTypeId> {
    pub heap: H,
    pub nullable: bool,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Component<H = HeapTypeId> {
    I32,
    I64,
    F32,
    F64,
    Ref(HeapRef<H>),
}

#[derive(Debug)]
pub struct HeapType {
    pub exact: PersistentExactTypeId,
    pub fields: Vec<Component>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Field {
    pub owner: HeapTypeId,
    pub index: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Conversion {
    Identity,
    SignExtend8,
    SignExtend16,
    ZeroExtend8,
    ZeroExtend16,
}

/// Physical component order and integer conversions of one logical value.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ValuePlan {
    pub components: Vec<Component>,
    pub conversion: Conversion,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CallAbi {
    pub parameters: Vec<ValuePlan>,
    pub result: ValuePlan,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Place {
    AddressToken { offset: u32 },
    Components(Vec<Component>),
    Linear { offset: u32, bytes: ByteValue },
}

#[derive(Debug)]
pub struct Execution {
    pub body: PersistentCallableBodyId,
    pub signature: CallAbi,
    pub frame_size: u32,
}

pub struct ModuleInfo {
    pub target: GcTarget,
    pub heap: Arena<HeapType>,
}

pub struct Exports {
    pub entry: Option<PersistentCallableBodyId>,
}

impl ModuleData for ModuleInfo {
    type Execution = Execution;
    type Exports = Exports;
}

#[derive(Debug)]
pub enum Operation {
    StructNew {
        out: TempId,
        heap: HeapTypeId,
    },
    StructGet {
        out: TempId,
        object: Value,
        field: Field,
    },
    StructSet {
        object: Value,
        field: Field,
        value: Value,
    },
    Call {
        out: Option<TempId>,
        target: PersistentCallableBodyId,
        arguments: Vec<Value>,
    },
}

/// Logical signatures and type bindings available before body lowering.
pub struct PlanningInput {
    pub target: GcTarget,
    pub types: std::collections::HashMap<crate::ValueShape, crate::LirType>,
    pub signatures: std::collections::BTreeMap<PersistentCallableBodyId, crate::ValueSignature>,
}

pub type CallPlans = std::collections::BTreeMap<PersistentCallableBodyId, CallAbi>;

/// Stable references replace per-Cone indices at emission. Most of a body
/// consists of bytes that can be copied to the final module unchanged.
pub type MemberType = Component<PersistentExactTypeId>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Fragment {
    Bytes(Vec<u8>),
    StructNew(PersistentExactTypeId),
    StructGet(PersistentExactTypeId, u32),
    StructSet(PersistentExactTypeId, u32),
    Call(PersistentCallableBodyId),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FunctionMember {
    pub parameters: Vec<MemberType>,
    pub results: Vec<MemberType>,
    pub locals: Vec<MemberType>,
    pub code: Vec<Fragment>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Members {
    pub target: TargetProfileId,
    pub heap: std::collections::BTreeMap<PersistentExactTypeId, Vec<MemberType>>,
    pub functions: std::collections::BTreeMap<PersistentCallableBodyId, FunctionMember>,
}

/// Flatten the already chosen representation. Heap references remain typed,
/// even when the same representation occurs inside an aggregate.
pub fn components(ty: &crate::LirType) -> Result<Vec<Component>, &'static str> {
    use crate::{LirType as T, PointerKind as P};
    fn append(ty: &T, out: &mut Vec<Component>) -> Result<(), &'static str> {
        let scalar = match ty {
            T::I1 | T::I8 | T::I16 | T::I32 | T::Ptr(P::Raw | P::Code) => Component::I32,
            T::I64 | T::MachineScalar(_) => Component::I64,
            T::F32 => Component::F32,
            T::F64 => Component::F64,
            T::EngineRef(r) => Component::Ref(*r),
            T::Aggregate(parts) => {
                for part in parts {
                    append(part, out)?;
                }
                return Ok(());
            }
            _ => return Err("no Wasm component projection for a native physical type"),
        };
        out.push(scalar);
        Ok(())
    }
    let mut result = Vec::new();
    append(ty, &mut result)?;
    Ok(result)
}

/// The member encoding is independent of the engine runtime ABI.
pub fn backend_id() -> scoop_identity::BackendProfileWireId {
    let id =
        scoop_identity::BackendProfileId::new("wasm-gc", 1).expect("canonical backend profile");
    scoop_identity::BackendProfileWireId::new(id)
}
