//! The data needed for an engine-managed heap and Wasm calls.

use la_arena::{Arena, Idx};
use scoop_identity::{PersistentCallableBodyId, PersistentExactTypeId, TargetProfileId};

use crate::{ModuleData, TargetDataLayout, TempId, Value};

/// Linear addresses and static function indices have separate domains.
/// A heap reference belongs to neither of them.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct GcTargetProfile {
    pub id: TargetProfileId,
    pub canonical: &'static str,
    pub arch: &'static str,
    pub os: &'static str,
    pub environment: &'static str,
    pub layout: &'static TargetDataLayout,
}

pub use scoop_identity::WasmHostImport as HostImport;

mod linear;
pub use linear::*;
pub type GcTarget = &'static GcTargetProfile;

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
    pub borrow: Option<BorrowLayout>,
    pub diagnostic_name: Option<String>,
    pub imported: bool,
    pub exact: PersistentExactTypeId,
    pub fields: Vec<Component>,
    pub columns: Option<Vec<Column>>,
    pub base: Option<HeapTypeId>,
    pub dispatch: std::collections::BTreeMap<TypeRef, Vec<BodyRef>>,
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
pub struct ValuePlan<H = HeapTypeId> {
    pub components: Vec<Component<H>>,
    pub conversion: Conversion,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CallAbi<H = HeapTypeId> {
    pub parameters: Vec<ValuePlan<H>>,
    pub result: ValuePlan<H>,
}

impl Conversion {
    pub fn integer(kind: crate::IntegerKind) -> Conversion {
        use crate::{IntegerSignedness::*, IntegerWidth::*};
        match (kind.width(), kind.signedness()) {
            (W8, Signed) => Conversion::SignExtend8,
            (W16, Signed) => Conversion::SignExtend16,
            (W8, Unsigned) => Conversion::ZeroExtend8,
            (W16, Unsigned) => Conversion::ZeroExtend16,
            (W32 | W64, _) => Conversion::Identity,
        }
    }
}

impl ValuePlan {
    pub fn new(
        data: &TargetDataLayout,
        value: &crate::AbiPlanningValue<crate::LirType>,
    ) -> Result<Self, &'static str> {
        use crate::{ScalarRepresentationKindV1 as Scalar, ValueShape as S};
        let conversion = match &value.shape {
            S::Scalar(Scalar::Integer(kind)) | S::IntegralEnum(_, kind) => {
                Conversion::integer(*kind)
            }
            _ => Conversion::Identity,
        };
        Ok(Self {
            components: components(data, &value.storage)?,
            conversion,
        })
    }
}

/// A projected logical slot, independent of the final Wasm type and table indices.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum DispatchView<H = HeapTypeId> {
    Virtual(H),
    Interface(H),
    Closure(H),
}

impl<H: Copy> DispatchView<H> {
    pub fn owner(self) -> H {
        match self {
            Self::Virtual(id) | Self::Interface(id) | Self::Closure(id) => id,
        }
    }
    pub fn map<K>(self, f: impl FnOnce(H) -> K) -> DispatchView<K> {
        match self {
            Self::Virtual(id) => DispatchView::Virtual(f(id)),
            Self::Interface(id) => DispatchView::Interface(f(id)),
            Self::Closure(id) => DispatchView::Closure(f(id)),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Place {
    AddressToken {
        offset: u32,
    },
    Components(Vec<Component>),
    Linear {
        offset: u32,
        fields: Box<[LinearField]>,
    },
}

/// The offset is held by the engine-managed frame, never by a movable
/// object address in linear memory. A yielded step keeps the interval.
#[derive(Clone, Copy, Debug)]
pub struct StableFrame {
    pub base: Field,
    pub size: u32,
    pub completion: StepCompletion,
}
#[derive(Clone, Copy, Debug)]
pub enum StepCompletion {
    Tag(u32),
    NonNull,
    NonZero,
}

#[derive(Debug)]
pub struct Execution {
    pub stable: Option<StableFrame>,
    pub body: PersistentCallableBodyId,
    pub signature: std::sync::Arc<CallAbi>,
    pub frame_size: u32,
}

pub struct ModuleInfo {
    pub relations: TypeRelations,
    pub globals: std::collections::BTreeMap<StaticRef, (StaticLayout, StaticImage)>,
    pub constants: std::collections::BTreeMap<ConstantRef, Constant>,
    pub identity: std::collections::BTreeMap<PersistentCallableBodyId, BodyIdentity>,
    pub imports: std::collections::BTreeMap<BodyRef, Callable>,
    pub target: GcTarget,
    pub heap: Arena<HeapType>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Entry<T> {
    pub main: T,
    /// Already resolved by MIR. No argument construction for a nullary main.
    pub arguments: Option<T>,
}

pub struct Exports {
    pub entry: Option<Entry<PersistentCallableBodyId>>,
    pub eager: Vec<PersistentCallableBodyId>,
}

impl ModuleData for ModuleInfo {
    type Execution = Execution;
    type Exports = Exports;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColumnStart(pub u32);

#[derive(Debug)]
pub enum Operation {
    BeginBorrow {
        owner: HeapTypeId,
        object: Value,
        out: TempId,
    },
    EndBorrow {
        owner: HeapTypeId,
        object: Value,
        state: Value,
    },
    AllocationOverflow,
    Host {
        out: Option<TempId>,
        import: HostImport,
        arguments: Vec<Value>,
    },
    FunctionAddress {
        out: TempId,
        target: PersistentCallableBodyId,
    },
    StaticAddress {
        out: TempId,
        id: StaticRef,
    },
    StaticGet {
        out: TempId,
        id: StaticRef,
    },
    StaticSet {
        value: Value,
        id: StaticRef,
    },
    Enter {
        out: TempId,
        id: StaticRef,
    },
    Finish {
        id: StaticRef,
        failed: bool,
    },
    Cycle {
        out: TempId,
        id: StaticRef,
    },
    ForkTask {
        out: TempId,
        root: Value,
        task: HeapTypeId,
    },
    EnsureTask {
        out: TempId,
        current: Value,
        task: HeapTypeId,
    },
    Lookup {
        out: TempId,
        head: Value,
        node: HeapTypeId,
        key: scoop_identity::ContextKey,
    },
    OptionalField {
        out: TempId,
        object: Value,
        field: Field,
    },
    IsPresent {
        out: TempId,
        value: Value,
    },
    PrintTrace {
        object: Value,
        owner: HeapTypeId,
    },
    StringCopy {
        out: TempId,
        source: crate::StringCopySource<HeapTypeId>,
        owner: HeapTypeId,
    },
    ByteCopy {
        source: crate::ByteCopySource<HeapTypeId>,
        target: Value,
        start: Value,
        owner: HeapTypeId,
    },
    Concat {
        out: TempId,
        parts: Vec<crate::StringConcatPart>,
        owner: HeapTypeId,
    },
    Character {
        out: TempId,
        string: Value,
        index: Value,
    },
    Compare {
        out: TempId,
        a: Value,
        b: Value,
    },
    Constant {
        out: TempId,
        id: ConstantRef,
    },
    Raise {
        exception: Value,
        tag: HeapTypeId,
    },
    ArrayAllocate {
        owner: HeapTypeId,
        out: TempId,
        allocation: crate::ArrayAllocation<HeapTypeId>,
    },
    ArrayAccess {
        owner: HeapTypeId,
        access: crate::ArrayAccess<ColumnStart>,
    },
    /// A cast narrows an already checked source reference. A test uses
    /// nominal identity, including views whose fields happen to coincide.
    Cast {
        out: TempId,
        object: Value,
        target: HeapTypeId,
    },
    IsInstance {
        out: TempId,
        object: Value,
        target: HeapTypeId,
    },
    InterfaceTable {
        out: TempId,
        object: Value,
        target: HeapTypeId,
    },
    /// Clear an uninitialized value or an inactive variant payload.
    Zero {
        out: TempId,
    },
    /// A contiguous slice of the flattened components. The result type
    /// supplies the count and restores non-null reference types.
    ExtractBytes {
        out: TempId,
        value: Value,
        fields: Vec<LinearField>,
    },
    ReplaceBytes {
        out: TempId,
        source: Value,
        field: u32,
        value: Value,
    },
    Project {
        out: TempId,
        value: Value,
        start: u32,
    },
    NicheTag {
        out: TempId,
        value: Value,
        payload: u32,
    },
    IntegralTag {
        out: TempId,
        value: Value,
        kind: crate::IntegerKind,
        variants: Vec<u64>,
    },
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
    Indirect {
        out: Option<TempId>,
        receiver: Value,
        arguments: Vec<Value>,
        signature: std::sync::Arc<CallAbi>,
    },
    Dispatch {
        out: Option<TempId>,
        view: DispatchView,
        slot: u32,
        receiver: Value,
        arguments: Vec<Value>,
        signature: std::sync::Arc<CallAbi>,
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
    pub values: Arena<crate::AbiPlanningValue<crate::LirType>>,
    pub requests: Arena<CallRequest>,
}

pub struct CallRequest {
    pub name: String,
    pub parameters: Vec<crate::AbiPlanningValueId<crate::LirType>>,
    pub result: crate::AbiPlanningValueId<crate::LirType>,
}

pub type CallRequestId = Idx<CallRequest>;
pub type CallPlans = la_arena::ArenaMap<CallRequestId, std::sync::Arc<CallAbi>>;

mod members;
mod wire;
pub use members::*;

fn address_component(pointer: crate::PointerRepresentation) -> Component {
    match pointer.carrier() {
        crate::InternalPointerCarrier::BitPreservingU32 => Component::I32,
        crate::InternalPointerCarrier::BitPreservingU64 => Component::I64,
    }
}

/// Flatten the already chosen representation. Heap references remain typed,
/// even when the same representation occurs inside an aggregate.
pub fn components(
    data: &TargetDataLayout,
    ty: &crate::LirType,
) -> Result<Vec<Component>, &'static str> {
    use crate::{LirType as T, PointerKind as P};
    fn append(
        data: &TargetDataLayout,
        ty: &T,
        out: &mut Vec<Component>,
    ) -> Result<(), &'static str> {
        let scalar = match ty {
            T::I1 | T::I8 | T::I16 | T::I32 => Component::I32,
            T::Ptr(P::Raw) => address_component(data.data_pointer),
            T::Ptr(P::Code) => address_component(data.code_pointer),
            T::I64 | T::MachineScalar(_) => Component::I64,
            T::F32 => Component::F32,
            T::F64 => Component::F64,
            T::EngineRef(r) => Component::Ref(*r),
            T::WasmRecord(record) => {
                for lane in record.lanes() {
                    out.push(if lane.width > 4 {
                        Component::I64
                    } else {
                        Component::I32
                    });
                }
                return Ok(());
            }
            T::Aggregate(parts) => {
                for part in parts {
                    append(data, part, out)?;
                }
                return Ok(());
            }
            _ => return Err("no Wasm component projection for a native physical type"),
        };
        out.push(scalar);
        Ok(())
    }
    let mut result = Vec::new();
    append(data, ty, &mut result)?;
    Ok(result)
}

/// The member encoding is independent of the engine runtime ABI.
pub fn backend_id() -> scoop_identity::BackendProfileWireId {
    let id =
        scoop_identity::BackendProfileId::new("wasm-gc", 2).expect("canonical backend profile");
    scoop_identity::BackendProfileWireId::new(id)
}

pub fn dump(module: &crate::Module<ModuleInfo>) -> String {
    use std::fmt::Write;
    let mut out = format!(
        "module {} {}\n",
        module.cone, module.target.target.canonical
    );
    for (id, ty) in module.target.heap.iter() {
        writeln!(out, "heap {id:?} {} {:?}", ty.exact, ty.fields).unwrap();
    }
    for f in &module.functions {
        let symbol = scoop_identity::MangledSymbol::from_key(
            &scoop_identity::PersistentSymbolKey::CallableBody(f.execution.body),
        );
        writeln!(
            out,
            "function {} @{} {:?}",
            f.debug_name,
            symbol.as_str(),
            f.execution
        )
        .unwrap();
        for (id, block) in f.blocks.iter() {
            writeln!(out, "  {id:?}:").unwrap();
            for instruction in block.instructions.iter() {
                writeln!(out, "    {instruction:?}").unwrap();
            }
            writeln!(out, "    {:?}", block.terminator).unwrap();
        }
    }
    out
}

/// Each column is a GC array of scalar values or traced references.
/// A present, empty column list represents an array of zero-sized values.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Column<H = HeapTypeId> {
    Byte,
    Short,
    Value(Component<H>),
}
impl<H: Copy> Column<H> {
    pub fn map<K>(self, f: impl FnOnce(H) -> K) -> Column<K> {
        match self {
            Self::Byte => Column::Byte,
            Self::Short => Column::Short,
            Self::Value(ty) => Column::Value(ty.map(f)),
        }
    }
}
pub fn columns(data: &TargetDataLayout, ty: &crate::LirType) -> Result<Vec<Column>, &'static str> {
    use crate::LirType as T;
    fn append(data: &TargetDataLayout, ty: &T, out: &mut Vec<Column>) -> Result<(), &'static str> {
        match ty {
            T::Aggregate(parts) => {
                for part in parts {
                    append(data, part, out)?
                }
            }
            T::I1 | T::I8 => out.push(Column::Byte),
            T::I16 => out.push(Column::Short),
            _ => out.extend(components(data, ty)?.into_iter().map(Column::Value)),
        }
        Ok(())
    }
    let mut out = vec![];
    append(data, ty, &mut out)?;
    Ok(out)
}
