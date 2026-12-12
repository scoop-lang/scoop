//! Lower resolved HIR into MIR functions, globals and concrete types.
//!
//! Function bodies become control-flow graphs with explicit evaluation order,
//! calls, exceptional exits and cleanup. Capture lowering makes the storage
//! of lambdas and suspended functions explicit. MIR optimizations operate on
//! these representations before target-specific layout in LIR.
//!
//! See `docs/specs/SCOOP-IMPL-SPEC.md` sections 2.3 and 2.19.

use std::collections::{HashMap, HashSet};

use la_arena::Arena;
use scoop_hir::concrete as hir;
use scoop_hir::concrete::Span;
use scoop_mir as mir;

fn source_span(span: Span) -> mir::SourceSpan {
    mir::SourceSpan::new(u64::from(span.start), u64::from(span.end))
        .expect("concrete HIR source spans are ordered")
}

mod cfg;
mod closures;
mod context;
mod coroutine;
mod coroutine_registry;
mod cross_cone_bridge;
mod cross_cone_callables;
mod task_context;
pub use cross_cone_callables::{SourceMirCallableProductionError, lower_source_callable_bindings};
mod cross_cone_constructors;
mod cross_cone_dispatch;
mod cross_cone_equality;
mod cross_cone_exports;
pub use cross_cone_constructors::{
    SourceMirConstructorProductionError, lower_constructor_bindings,
};
pub use cross_cone_dispatch::{SourceMirDispatchProductionError, lower_dispatch_schemas};
pub use cross_cone_equality::{SourceMirEqualityProductionError, lower_derived_equality_bindings};
pub use cross_cone_exports::{
    MirTypeBridgeDependencyTablesV1, MirTypeBridgeExportInputV1,
    MirTypeBridgeExportProductionError, MirTypeBridgeUseLoweringError,
    lower_type_bridge_dependencies, lower_type_bridge_exports,
    lower_type_bridge_initialization_units,
};
mod cross_cone_types;
pub use cross_cone_types::{
    SourceMirTypeProductionError, lower_source_type_exports, lower_type_exports,
};
mod current;
mod dispatch;
mod dynamic_adapters;
mod globals;
mod initialization;
mod instances;
mod local_values;
mod lowering_support;
mod members;
mod nominals;
mod optimization;
mod profiling;
pub use profiling::ProfilingInput;
mod throwable;
pub use optimization::{MirOptimizationOptions, ReceiverFeedback};
mod immortals;
mod pipeline;
mod production;
mod singletons;
mod source_callables;
mod structured;
mod types;

pub use cross_cone_bridge::{CrossConeMirBridgeLoweringError, lower_cross_cone_bridge_section};
pub use current::{CurrentConeMirLoweringError, lower_current_cone};
pub use production::{MirProductionLoweringError, lower_production_section};

use context::*;
use dynamic_adapters::{DynamicAdapterDefinitions, request_dynamic_adapter};
use globals::*;
use immortals::ImmortalRegistry;
use local_values::*;
use lowering_support::*;
pub use source_callables::SourceCallableLoweringError;
use source_callables::*;

use coroutine_registry::{CoroutineRegistry, SuspendSource};
use instances::InstanceRegistry;
use structured as smir;
use types::{
    BoxedRegistry, EnumRegistry, InterfaceRegistry, SourceExactTypeRegistry, StructRegistry, Types,
    exact_function_identity, is_boxable, is_reference_mir, lower_integer_constant,
    lower_integer_kind, mir_type_gc_free, remap_idx,
};

/// Lower one output-sealed LocalConcrete HIR graph whose compiler protocols
/// are defined by declarations in that graph.
pub fn lower(
    output: &scoop_hir::LocalConcreteHirOutput,
) -> Result<mir::Module, DefinedCoreMirLoweringError> {
    assert!(
        output.module().imported_dependency_callables.is_empty()
            && output.module().imported_derived_equalities.is_empty(),
        "an imported HIR graph requires lower_current_cone"
    );
    let hir::ConcreteCoreProtocols::Defined(_) = &output.module().core_protocols else {
        return Err(DefinedCoreMirLoweringError::ImportedProtocols);
    };
    let mut module = lower_with_dependencies(
        output,
        Arena::new(),
        HashMap::new(),
        Vec::new(),
        &[],
        MirOptimizationOptions::default(),
        None,
    )
    .map_err(DefinedCoreMirLoweringError::SourceCallable)?
    .0;
    throwable::prepare(&mut module, output.module());
    Ok(module)
}

mod imported_bodies;
mod imported_callables;
use imported_callables::{ImportedCallableEntry, ImportedCallableTarget};

type ImportedCallableMap = HashMap<hir::ImportedDependencyCallableUseId, ImportedCallableTarget>;

fn lower_with_dependencies(
    output: &scoop_hir::LocalConcreteHirOutput,
    external_callables: Arena<mir::ExternalCallableUse>,
    imported_dependency_callable_map: ImportedCallableMap,
    imported_singletons: Vec<(mir::ParamFreeMirObjectValueV1, mir::ExternalCallableUseId)>,
    external_signature_types: &[hir::TypeId],
    optimization: MirOptimizationOptions,
    profiling: Option<profiling::PlanMode>,
) -> Result<(mir::Module, imported_bodies::ImportedBodies), SourceCallableLoweringError> {
    let module = output.module();
    let shape_support = output.materialization().roots();
    let output = match output.output_kind() {
        scoop_hir::LocalConeOutputKind::Library => LoweringOutput::Library,
        scoop_hir::LocalConeOutputKind::NativeApp { local_entry } => {
            LoweringOutput::NativeApp(local_entry.local_function().function())
        }
        scoop_hir::LocalConeOutputKind::Executable { local_entry } => {
            LoweringOutput::Executable(local_entry.local_function().function())
        }
    };
    Lowerer {
        output,
        debug_records: mir::DebugRecords::default(),
        coroutine_elision: optimization.coroutine_elision,
        inline_suspend: optimization.inline,
        profiling,
        core_protocols: module.core_protocols.clone(),
        functions: Arena::new(),
        extern_functions: Arena::new(),
        extern_map: HashMap::new(),
        globals: Arena::new(),
        global_map: HashMap::new(),
        initialization_units: Arena::new(),
        initialization_failure_roots: Arena::new(),
        objects: Arena::new(),
        object_types: Arena::new(),
        singleton_values: Arena::new(),
        singleton_published_roots: Arena::new(),
        singleton_root_map: HashMap::new(),
        imported_singletons,
        imported_singleton_map: HashMap::new(),
        callback_bridges: Arena::new(),
        callback_by_target: HashMap::new(),
        foreign_callback_adapters: Arena::new(),
        foreign_callback_families: Arena::new(),
        foreign_callback_family_by_callback: HashMap::new(),
        foreign_callback_bridges: Arena::new(),
        foreign_callback_by_application: HashMap::new(),
        top_level: Vec::new(),
        immortals: ImmortalRegistry::default(),
        structs: StructRegistry::default(),
        struct_map: HashMap::new(),
        classes: Arena::new(),
        class_map: HashMap::new(),
        interfaces: InterfaceRegistry::default(),
        method_slots: HashMap::new(),
        function_map: HashMap::new(),
        instances: InstanceRegistry::default(),
        enums: EnumRegistry::default(),
        boxed: BoxedRegistry::default(),
        ctors: HashMap::new(),
        struct_ctors: HashMap::new(),
        shell: type_context(
            module.cone,
            &Arena::new(),
            &Arena::new(),
            &Arena::new(),
            &Arena::new(),
        ),
        source_exact_types: SourceExactTypeRegistry::default(),
        source_callables: Vec::new(),
        local_values: LocalValueRegistry::default(),
        coroutines: CoroutineRegistry::default(),
        suspend_sources: Vec::new(),
        closure_classes: Arena::new(),
        closure_invokes: Arena::new(),
        lambda_closures: HashMap::new(),
        anonymous_closures: HashMap::new(),
        reference_closures: HashMap::new(),
        closure_by_function: HashMap::new(),
        closure_capture_indices: HashMap::new(),
        closure_receiver_indices: HashMap::new(),
        closure_environments: Vec::new(),
        function_bridges: Vec::new(),
        closure_adapters: Arena::new(),
        closure_adapter_by_types: HashMap::new(),
        dynamic_closure_adapters: Arena::new(),
        dynamic_adapter_by_target: HashMap::new(),
        function_bridge_targets: Vec::new(),
        finalized_function_bridges: HashSet::new(),
        interface_adjusts: Vec::new(),
        external_callables,
        imported_dependency_callable_map,
    }
    .run(module, shape_support, external_signature_types)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DefinedCoreMirLoweringError {
    SourceCallable(SourceCallableLoweringError),
    ImportedProtocols,
}

impl std::fmt::Display for DefinedCoreMirLoweringError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SourceCallable(error) => error.fmt(formatter),
            Self::ImportedProtocols => formatter
                .write_str("defined-core MIR lowering cannot consume imported core protocols"),
        }
    }
}

impl std::error::Error for DefinedCoreMirLoweringError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::SourceCallable(error) => Some(error),
            Self::ImportedProtocols => None,
        }
    }
}

fn defined_protocols(protocols: &hir::ConcreteCoreProtocols) -> &hir::DefinedConcreteCoreProtocols {
    let hir::ConcreteCoreProtocols::Defined(protocols) = protocols else {
        panic!("this operation requires concrete local protocol types");
    };
    protocols
}

struct Lowerer {
    output: LoweringOutput,
    debug_records: mir::DebugRecords,
    /// Complete typed protocol declarations retained from the HIR input.
    core_protocols: hir::ConcreteCoreProtocols,
    functions: Arena<mir::Function>,
    extern_functions: Arena<mir::ExternFunction>,
    extern_map: HashMap<hir::ExternFunctionId, mir::ExternFunctionId>,
    globals: Arena<mir::Global>,
    global_map: HashMap<hir::GlobalId, mir::GlobalId>,
    initialization_units: Arena<mir::InitializationUnit>,
    initialization_failure_roots: Arena<mir::InitializationFailureRoot>,
    objects: Arena<mir::ObjectDef>,
    object_types: Arena<mir::ObjectType>,
    singleton_values: Arena<mir::SingletonValue>,
    singleton_published_roots: Arena<mir::SingletonPublishedRoot>,
    singleton_root_map: HashMap<hir::SingletonPublishedRootId, mir::SingletonPublishedRootId>,
    imported_singletons: Vec<(mir::ParamFreeMirObjectValueV1, mir::ExternalCallableUseId)>,
    imported_singleton_map: HashMap<
        scoop_identity::PersistentObjectValueId,
        (mir::ExternalCallableUseId, mir::GlobalId),
    >,
    callback_bridges: Arena<mir::CallbackBridge>,
    callback_by_target: HashMap<(mir::FunctionId, mir::FunctionTypeId), mir::CallbackBridgeId>,
    foreign_callback_adapters: Arena<mir::ForeignCallbackAdapter>,
    foreign_callback_families: Arena<mir::ForeignCallbackFamily>,
    foreign_callback_family_by_callback: HashMap<mir::StructId, mir::ForeignCallbackFamilyId>,
    foreign_callback_bridges: Arena<mir::ForeignCallbackBridge>,
    foreign_callback_by_application:
        HashMap<hir::PersistentCallbackApplicationId, mir::ForeignCallbackBridgeId>,
    /// User functions in declaration order (intrinsics have no MIR body).
    top_level: Vec<mir::FunctionId>,
    immortals: ImmortalRegistry,
    /// MIR struct definitions transposed from local-concrete HIR.
    structs: StructRegistry,
    /// Local-concrete HIR struct -> MIR struct.
    struct_map: HashMap<hir::StructId, mir::StructId>,
    classes: Arena<mir::ClassDef>,
    /// HIR class -> MIR class (arena transposed in declaration order).
    class_map: HashMap<hir::ClassId, mir::ClassId>,
    /// Concrete MIR interface applications, created on demand from their
    /// already-specialized HIR definitions.
    interfaces: InterfaceRegistry,
    /// Typed HIR virtual-family identity -> vtable slot, per class.
    method_slots: HashMap<mir::ClassId, HashMap<hir::VirtualMethodId, u32>>,
    /// Local-concrete HIR user function -> MIR function.
    function_map: HashMap<hir::FunctionId, mir::FunctionId>,
    instances: InstanceRegistry,
    enums: EnumRegistry,
    /// Boxed value types discovered while lowering bodies.
    boxed: BoxedRegistry,
    /// Local-concrete hidden constructor callable -> MIR function.
    ctors: HashMap<hir::ClassConstructorId, mir::FunctionId>,
    /// Local-concrete value constructor -> MIR hidden callable.
    struct_ctors: HashMap<hir::StructConstructorId, mir::FunctionId>,
    /// Type context kept in arena lockstep with definitions while lowering.
    shell: mir::Module,
    /// Exact HIR type relations registered as types cross into MIR.
    source_exact_types: SourceExactTypeRegistry,
    /// Typed MIR locations of callables transposed from LocalConcrete HIR.
    source_callables: Vec<(mir::FunctionId, SourceCallable)>,
    /// Typed MIR locations of transposed and MIR-generated semantic values.
    local_values: LocalValueRegistry,
    /// Declaration indices of `Option`'s `Some` / `None` variants.
    coroutines: CoroutineRegistry,
    coroutine_elision: bool,
    profiling: Option<profiling::PlanMode>,
    inline_suspend: bool,
    suspend_sources: Vec<SuspendSource>,
    closure_classes: Arena<mir::ClosureClass>,
    closure_invokes: Arena<mir::ClosureInvokeFunction>,
    lambda_closures: HashMap<hir::LambdaId, mir::ClosureClassId>,
    anonymous_closures: HashMap<hir::AnonymousFunctionId, mir::ClosureClassId>,
    reference_closures: HashMap<hir::CallableReferenceId, mir::ClosureClassId>,
    /// Generated HIR invoke body -> its concrete closure class.
    closure_by_function: HashMap<hir::FunctionId, mir::ClosureClassId>,
    /// HIR lexical binding -> concrete inline field index for one closure.
    closure_capture_indices: HashMap<(mir::ClosureClassId, hir::BindingId), u32>,
    /// Bound callable-reference receiver -> persistent-id-ordered field index.
    closure_receiver_indices: HashMap<mir::ClosureClassId, u32>,
    /// Persistent generated type and field identities for source closures.
    closure_environments: Vec<mir::ClosureEnvironment>,
    /// Persistent identities for generated closure forwarding entries.
    function_bridges: Vec<mir::FunctionBridgeMaterialization>,
    closure_adapters: Arena<mir::ClosureAdapter>,
    closure_adapter_by_types:
        HashMap<(mir::FunctionTypeId, mir::FunctionTypeId), mir::ClosureAdapterId>,
    dynamic_closure_adapters: Arena<mir::DynamicClosureAdapter>,
    dynamic_adapter_by_target: HashMap<mir::FunctionTypeId, mir::DynamicClosureAdapterId>,
    function_bridge_targets: Vec<mir::FunctionTypeId>,
    finalized_function_bridges: HashSet<(mir::ClosureClassId, mir::FunctionTypeId)>,
    /// Persistent identity and exact physical itable location of every box
    /// adjust thunk.
    interface_adjusts: Vec<mir::InterfaceAdjust>,
    external_callables: Arena<mir::ExternalCallableUse>,
    imported_dependency_callable_map: ImportedCallableMap,
}

#[derive(Clone, Copy)]
enum LoweringOutput {
    Library,
    Executable(hir::FunctionId),
    NativeApp(hir::FunctionId),
}

fn materialization_odr_group(
    module: &hir::Module,
    materialization: hir::CallableMaterialization,
) -> Option<hir::OdrGroupId> {
    match materialization.context() {
        hir::CallableMaterializationContext::NoSubstitution => None,
        hir::CallableMaterializationContext::Application(application) => Some(
            module
                .callable_applications
                .odr(application)
                .expect("a callable materialization references its application")
                .group(),
        ),
        hir::CallableMaterializationContext::InitializationApplication(unit) => {
            Some(initialization_odr_group(module, unit))
        }
    }
}

fn initialization_odr_group(
    module: &hir::Module,
    identity: hir::PersistentInitializationUnitId,
) -> hir::OdrGroupId {
    try_initialization_odr_group(module, identity)
        .expect("an initialization application retains its concrete specialization")
}

fn try_initialization_odr_group(
    module: &hir::Module,
    identity: hir::PersistentInitializationUnitId,
) -> Result<hir::OdrGroupId, SourceCallableLoweringError> {
    let specialization = module
        .initialization_units
        .iter()
        .find(|(_, unit)| unit.identity.id() == identity)
        .and_then(|(_, unit)| unit.identity.key().specialization_key())
        .ok_or(SourceCallableLoweringError::InvalidInitializationUnit(
            identity,
        ))?;
    hir::OdrGroupId::from_key(&specialization)
        .map_err(SourceCallableLoweringError::InitializationGroup)
}

fn finish_cfg_body(
    local_values: &mut LocalValueRegistry,
    coroutines: &mut CoroutineRegistry,
    function: mir::FunctionId,
    owner: hir::CallableMaterialization,
    lowered: cfg::LoweredBody,
) -> mir::Body {
    local_values.record_generated(function, owner, &lowered.generated_values);
    coroutines.record_call_sites(function, lowered.call_sites);
    lowered.body
}

mod body;

use body::BodyLowerer;

#[cfg(test)]
mod tests;
