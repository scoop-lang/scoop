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
pub struct HeapRef {
    pub heap: HeapTypeId,
    pub nullable: bool,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Component {
    I32,
    I64,
    F32,
    F64,
    Ref(HeapRef),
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

/// Physical component order and integer conversions of one logical value.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ValuePlan {
    pub components: Vec<Component>,
    pub integer: Option<crate::IntegerKind>,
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
