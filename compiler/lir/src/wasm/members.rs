//! Stable cross-Cone type and callable references. A link member contains
//! no MIR, local arena ids or engine-specific module indices.
use super::*;
use scoop_identity::{
    ConeIdentity, DecodedExactCallableSignature, DecodedPersistentId, OdrGroupId,
};
use std::collections::BTreeMap;

pub type StaticRef = DecodedPersistentId<scoop_identity::PersistentStaticStorageId>;
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StaticLayout {
    pub linkage: Linkage,
    pub storage: StaticStorage,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StaticStorage {
    Globals(Vec<MemberType>),
    Linear { size: u32, alignment: u32 },
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StaticValue {
    Bits(u64),
    Constant(ConstantRef),
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StaticImage {
    Globals {
        values: Vec<StaticValue>,
        /// Only initialization failure roots carry a diagnostic path and state.
        unit: Option<String>,
    },
    Linear(Vec<u8>),
}

pub type CRef = DecodedPersistentId<scoop_identity::PersistentNativeExternalSymbolId>;
pub type BodyRef = DecodedPersistentId<PersistentCallableBodyId>;
pub type TypeRef = DecodedPersistentId<PersistentExactTypeId>;
/// Only the type tests and concrete closures in this Cone require signatures.
pub type TypeRelations = BTreeMap<TypeRef, crate::TypeDescriptorRelations<Option<TypeRef>>>;
pub type MemberType = Component<TypeRef>;
pub type ConstantRef = DecodedPersistentId<scoop_identity::PersistentImmortalObjectId>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Constant {
    pub owner: TypeRef,
    pub data: ConstantData,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ConstantData {
    Bytes(Vec<u8>),
    Files(Vec<(ConstantRef, ConstantRef)>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Linkage {
    Strong,
    Odr(DecodedPersistentId<OdrGroupId>),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BodyIdentity {
    pub linkage: Linkage,
    pub source: DecodedExactCallableSignature,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Callable {
    pub source: DecodedExactCallableSignature,
    pub effect: crate::GcEffect,
    pub abi: CallAbi<TypeRef>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Definition {
    pub linkage: Linkage,
    pub callable: Callable,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct HeapLayout {
    pub diagnostic_name: Option<String>,
    pub base: Option<TypeRef>,
    pub fields: Vec<MemberType>,
    pub columns: Option<Vec<Column<TypeRef>>>,
    /// The exact class or interface view followed by its resolved methods.
    pub dispatch: BTreeMap<TypeRef, Vec<BodyRef>>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Interface {
    pub relations: TypeRelations,
    pub globals: BTreeMap<StaticRef, StaticLayout>,
    pub entry: Option<Entry<BodyRef>>,
    /// Ensure functions in persistent initialization unit identity order.
    pub eager: Vec<BodyRef>,
    pub heap: BTreeMap<TypeRef, HeapLayout>,
    pub definitions: BTreeMap<BodyRef, Definition>,
    pub imports: BTreeMap<BodyRef, Callable>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Fragment {
    Callback(CallbackOp),
    CastNullable(TypeRef),
    /// The top is relative to the activation's stack region. Only a
    /// materialized address includes the base of the instance's storage.
    StackLoad,
    StackStore,
    StackAddress,
    ReserveLinear,
    ReleaseLinear,
    Host(HostImport),
    C(CRef),
    Bytes(Vec<u8>),
    Constant(ConstantRef),
    PrintTrace {
        owner: TypeRef,
        local: u32,
    },
    StaticAddress(StaticRef),
    StaticGet(StaticRef),
    StaticSet(StaticRef),
    Enter(StaticRef),
    Finish(StaticRef, bool),
    Cycle(StaticRef),
    TaskLoad(TypeRef),
    TaskStore(TypeRef),
    ContextKey(TypeRef),
    Throw(TypeRef),
    Catch(TypeRef),
    StructNew(TypeRef),
    ArrayNew(TypeRef, u32),
    Column(TypeRef, u32),
    ArrayRead(TypeRef, u32),
    ArrayWrite(TypeRef, u32),
    ArrayCopy(TypeRef, u32),
    LiteralCopy(TypeRef, Vec<u8>),
    StructGet(TypeRef, u32),
    StructSet(TypeRef, u32),
    FunctionAddress(BodyRef),
    Indirect(Box<CallAbi<TypeRef>>),
    Call(BodyRef),
    Cast(TypeRef),
    ClassIndex(TypeRef),
    Matches {
        target: TypeRef,
        local: u32,
    },
    InterfaceTable(TypeRef),
    Dispatch {
        view: DispatchView<TypeRef>,
        slot: u32,
        signature: Box<CallAbi<TypeRef>>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FunctionMember {
    pub locals: Vec<MemberType>,
    pub code: Vec<Fragment>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Code {
    pub c_signatures: BTreeMap<CRef, CallAbi<TypeRef>>,
    pub globals: BTreeMap<StaticRef, StaticImage>,
    pub functions: BTreeMap<BodyRef, FunctionMember>,
    pub constants: BTreeMap<ConstantRef, Constant>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Members {
    pub native_externals: crate::NativeExternalMetadata,
    pub target: TargetProfileId,
    pub cone: ConeIdentity,
    pub interface: Interface,
    pub code: Code,
}

impl<H: Copy> Component<H> {
    pub fn map<K>(self, project: impl FnOnce(H) -> K) -> Component<K> {
        match self {
            Component::I32 => Component::I32,
            Component::I64 => Component::I64,
            Component::F32 => Component::F32,
            Component::F64 => Component::F64,
            Component::Ref(reference) => Component::Ref(HeapRef {
                heap: project(reference.heap),
                nullable: reference.nullable,
            }),
        }
    }
}

impl ModuleInfo {
    pub fn member_columns(&self, owner: HeapTypeId) -> Option<Vec<Column<TypeRef>>> {
        self.heap[owner].columns.as_ref().map(|cols| {
            cols.iter()
                .map(|&c| c.map(|id| self.heap[id].exact.into()))
                .collect()
        })
    }
    pub fn member_type(&self, ty: Component) -> MemberType {
        ty.map(|id| self.heap[id].exact.into())
    }

    pub fn member_abi(&self, abi: &CallAbi) -> CallAbi<TypeRef> {
        let project = |value: &ValuePlan| ValuePlan {
            conversion: value.conversion,
            components: value
                .components
                .iter()
                .map(|&ty| self.member_type(ty))
                .collect(),
        };
        CallAbi {
            parameters: abi.parameters.iter().map(project).collect(),
            result: project(&abi.result),
        }
    }
}

/// An imported archive's compile-time view, without linked code.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Library {
    pub provider: ConeIdentity,
    pub target: TargetProfileId,
    pub interface: Interface,
}

/// Private Wasm functions for an instance's managed callback table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum CallbackOp {
    Register,
    Enter,
    Closure,
    Snapshot,
    Leave,
    Retain,
    Release,
    State,
    Failure,
}

impl CallbackOp {
    pub const ALL: [Self; 9] = [
        Self::Register,
        Self::Enter,
        Self::Closure,
        Self::Snapshot,
        Self::Leave,
        Self::Retain,
        Self::Release,
        Self::State,
        Self::Failure,
    ];
}
