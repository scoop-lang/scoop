//! The data needed for an engine-managed heap and Wasm calls.

use la_arena::{Arena, Idx};
use scoop_identity::{PersistentCallableBodyId, PersistentExactTypeId, TargetProfileId};

use crate::{ByteValue, ModuleData, TargetDataLayout, TempId, Value};

/// Linear addresses and static function indices have separate domains.
/// A heap reference belongs to neither of them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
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
    pub heap: std::collections::BTreeMap<PersistentExactTypeId, HeapTypeId>,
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
    pub entry: Option<PersistentCallableBodyId>,
}
