use super::*;

mod abi_parts;
mod call;
mod debug;
mod gc;
mod instruction;
mod interface_values;
mod local_storage;
mod memory;
mod roots;
mod thread_address;

/// Per-function emission state: everything instruction translation
/// needs, bundled to keep signatures small.
struct FnEmitter<'a, 'ctx> {
    profile: ValidatedBackendProfile,
    profile_counters: Option<(
        scoop_profile::Record,
        crate::profiling::LlvmProfileRecord<'ctx>,
    )>,
    debug: Option<std::cell::RefCell<crate::debug::FunctionDebug<'a, 'ctx>>>,
    context: &'ctx Context,
    managed_address_space: ManagedAddressSpace,
    optimize_allocations: bool,
    optimize_reference_writes: bool,
    direct_array_regions: bool,
    allocation_initialization_limit: u64,
    optimize_tlab_range: bool,
    reuse_thread_addresses: bool,
    llvm: &'a LlvmModule<'ctx>,
    builder: &'a inkwell::builder::Builder<'ctx>,
    function: &'a Function,
    llvm_function: inkwell::values::FunctionValue<'ctx>,
    current_block: scoop_lir::BlockId,
    current_instruction: usize,
    /// Entry block; enum temporaries are alloca'd here (see
    /// `entry_alloca`).
    entry_block: inkwell::basic_block::BasicBlock<'ctx>,
    /// Every LLVM basic block of the function, indexed by `BlockId`
    /// (invoke targets).
    llvm_blocks: &'a [inkwell::basic_block::BasicBlock<'ctx>],
    functions: &'a [Function],
    structs: &'a StructDefs,
    enums: &'a EnumDefs,
    extern_functions: &'a ExternFunctions,
    external_callables: &'a Arena<scoop_lir::ExternalCallable>,
    native_globals: &'a Arena<NativeGlobal>,
    native_global_bridges: &'a scoop_lir::NativeGlobalBridges,
    callback_bridges: &'a Arena<scoop_lir::CallbackBridge>,
    foreign_callback_families: &'a Arena<scoop_lir::ForeignCallbackFamily>,
    foreign_callback_bridges: &'a Arena<scoop_lir::ForeignCallbackBridge>,
    globals_arena: &'a Arena<Global>,
    globals: &'a BTreeMap<scoop_lir::GlobalId, GlobalValue<'ctx>>,
    initialization_units: &'a BTreeMap<scoop_lir::InitializationUnitId, GlobalValue<'ctx>>,
    /// Complete array metadata and descriptor globals, indexed directly by
    /// `ArrayTypeId`.
    arrays: &'a Arena<ArrayType>,
    array_tds: &'a BTreeMap<ArrayTypeId, GlobalValue<'ctx>>,
    type_descriptors: &'a Arena<scoop_lir::TypeDescriptor>,
    type_tds: &'a BTreeMap<scoop_lir::TypeDescriptorId, GlobalValue<'ctx>>,
    external_type_tds: &'a BTreeMap<scoop_lir::ExternalTypeDescriptorId, GlobalValue<'ctx>>,
    root_scans: Vec<PointerValue<'ctx>>,
    runtime_scans: crate::callable_runtime_scans::CallableRuntimeScanEmitter<'a, 'ctx>,
    target_data: &'a inkwell::targets::TargetData,
    /// Hidden result pointer for a physically indirect aggregate return.
    return_slot: Option<PointerValue<'ctx>>,
    allocas: HashMap<scoop_lir::LocalId, local_storage::LocalAllocation<'ctx>>,
    temps: HashMap<TempId, BasicValueEnum<'ctx>>,
    direct_results: HashMap<(BasicValueEnum<'ctx>, scoop_lir::AbiCoercion), BasicValueEnum<'ctx>>,
    /// Canonical addressable storage for every parameter/temporary named by
    /// a complete LIR root plan. Locals reuse their ordinary alloca. All
    /// post-safepoint uses reload from this storage, so values remain valid
    /// across arbitrary CFG joins instead of relying on a block-global SSA
    /// cache entry.
    root_storage: HashMap<scoop_lir::CallerRootSource, RootStorage<'ctx>>,
    /// Fresh interface snapshots belong only to one straight-line segment.
    interface_values: interface_values::StoredInterfaces<'ctx>,
    /// Sources used by each unwind successor, transposed from the complete
    /// per-invoke edge flags before LLVM block emission.
    unwind_root_sources: HashMap<scoop_lir::BlockId, Vec<&'a scoop_lir::CallerRoot>>,
    /// Landingpads reload the canonical storage selected by their invoke edges.
    compiler_unwind_blocks: HashSet<scoop_lir::BlockId>,
    compiler_invoke_index: u32,
    allocation_index: u32,
    /// The attached thread address stays stable throughout this invocation.
    cached_poll_state: Option<PointerValue<'ctx>>,
    /// Lazily initialized AS0 context address; its mutable fields are not cached.
    allocation_context_slot: Option<PointerValue<'ctx>>,
    /// Native address of the existing Context root; never caches its value.
    task_context_slot_cache: Option<PointerValue<'ctx>>,
    /// Collected only when allocation initialization can be optimized.
    allocation_addressed_locals: Option<HashSet<scoop_lir::LocalId>>,
    /// Nursery membership along one uninterrupted initialization path.
    young_allocation: Option<gc::YoungAllocation<'ctx>>,
    /// One ordinary field-write region, never retained across control flow or
    /// operations that can change the reference or publish/collect heap state.
    field_barrier: Option<gc::FieldBarrierCache<'ctx>>,
}

struct NativeTransition<'ctx> {
    frame: PointerValue<'ctx>,
    transition: PointerValue<'ctx>,
}

#[derive(Clone, Copy)]
struct RootStorage<'ctx> {
    pointer: PointerValue<'ctx>,
    ty: BasicTypeEnum<'ctx>,
}

struct ReloadedRootLeaf<'ctx> {
    storage: PointerValue<'ctx>,
    value: PointerValue<'ctx>,
}

impl FnEmitter<'_, '_> {
    fn safepoint_id(&self, site: scoop_lir::SafepointSiteRef) -> scoop_lir::SafepointId {
        self.function.execution.safepoints[site].runtime_id()
    }
}

struct CompilerRootTable<'ctx> {
    pointer: PointerValue<'ctx>,
}

struct StatepointLiveLeaf<'ctx> {
    storage: PointerValue<'ctx>,
    value: PointerValue<'ctx>,
    source: scoop_lir::CallerRootSource,
    byte_offset: u64,
    restore: bool,
}

struct MaterializedStatepointLive<'ctx> {
    arguments: HashMap<scoop_lir::CallerRootSource, BasicValueEnum<'ctx>>,
    leaves: Vec<StatepointLiveLeaf<'ctx>>,
}

impl<'ctx> MaterializedStatepointLive<'ctx> {
    fn interface_object(&self, value: Value) -> Option<PointerValue<'ctx>> {
        let source = match value {
            Value::Param(index) => scoop_lir::CallerRootSource::Param(index),
            Value::Local(id) => scoop_lir::CallerRootSource::Local(id),
            Value::Temp(id) => scoop_lir::CallerRootSource::Temp(id),
            _ => return None,
        };
        self.leaves
            .iter()
            .find(|leaf| leaf.source == source && leaf.byte_offset == 0)
            .map(|leaf| leaf.value)
    }
}

#[derive(Clone, Copy)]
enum NativeTransitionKind {
    Safe,
    Borrowed,
}

enum CallProtocol<'a> {
    Managed {
        safepoint: scoop_lir::SafepointId,
        live: &'a scoop_lir::StatepointLiveSet,
    },
    ManagedInvoke {
        safepoint: scoop_lir::SafepointId,
        roots: &'a scoop_lir::ExceptionalRootSet,
    },
    NoGc,
    NativeGcLeaf,
    ReleaseNativeLeaf,
    NativeSafe {
        safepoint: scoop_lir::SafepointId,
        roots: &'a scoop_lir::NativeSafeRootSet,
    },
    NativeBorrowed {
        safepoint: scoop_lir::SafepointId,
        roots: &'a scoop_lir::NativeBorrowedRootSet,
        result: scoop_lir::NativeBorrowedResultPublication<'a>,
    },
}

impl CallProtocol<'_> {
    fn safepoint(&self) -> Option<scoop_lir::SafepointId> {
        match self {
            Self::Managed { safepoint, .. }
            | Self::ManagedInvoke { safepoint, .. }
            | Self::NativeSafe { safepoint, .. }
            | Self::NativeBorrowed { safepoint, .. } => Some(*safepoint),
            Self::NoGc | Self::NativeGcLeaf | Self::ReleaseNativeLeaf => None,
        }
    }
}

enum TypedCallResult<'a> {
    Void,
    ElidedZst {
        out: TempId,
        value: &'a scoop_lir::ZeroSizedValue,
    },
    Direct {
        out: TempId,
        value: &'a scoop_lir::AbiDirectValue,
    },
    Indirect {
        storage: scoop_lir::LocalId,
        value: &'a scoop_lir::NativeValue,
        convention: scoop_lir::IndirectResultConvention,
    },
}

fn result_scan<'a>(result: &TypedCallResult<'a>) -> &'a RefScan {
    match result {
        TypedCallResult::Void | TypedCallResult::ElidedZst { .. } => &RefScan::None,
        TypedCallResult::Direct { value, .. } => value.scan(),
        TypedCallResult::Indirect { value, .. } => value.scan(),
    }
}

pub(super) fn emit_function<'ctx>(
    context: &'ctx Context,
    llvm: &LlvmModule<'ctx>,
    builder: &inkwell::builder::Builder<'ctx>,
    module_ctx: &ModuleCtx<'_, 'ctx>,
    function: &Function,
    surface: &scoop_lir::ObjectSymbolSurfaceV1,
    runtime_scan_plan: &scoop_lir::StrongCallableRuntimeScanPlanV1,
) -> Result<(), CodegenError> {
    // Pre-declared in the first pass of the selected object member.
    let llvm_function = llvm
        .get_function(function.symbol())
        .expect("function declared in the first pass");
    let profile_counters = module_ctx
        .profiling
        .then(|| crate::profiling::record(function))
        .map(|record| {
            let counters = u32::try_from(record.physical_count())
                .map_err(|_| CodegenError::internal("too many physical profile counters".into()))?;
            let llvm_record = crate::profiling::LlvmProfileRecord::new(
                llvm,
                llvm_function,
                record.hash,
                counters,
            )?;
            Ok::<_, CodegenError>((record, llvm_record))
        })
        .transpose()?;
    let mut debug = module_ctx
        .debug
        .and_then(|debug| debug.function(function, llvm_function));
    builder.unset_current_debug_location();
    if let Some(debug) = &mut debug {
        debug.set_location(builder, &scoop_source::DebugOrigin::Generated);
    }

    // A function containing a landing pad needs Scoop's closed-profile
    // personality (M25, runtime spec 5). Setting it also makes LLVM emit the
    // unwind table entry; the runtime-private record remains opaque here.
    // On macOS, LLVM 22.1 keeps this non-canonical personality in DWARF EH,
    // leaving all three compact personality slots available to native code.
    let has_landing_pad = function.blocks.iter().any(|(_, block)| {
        block.instructions.iter().any(|instruction| {
            matches!(
                instruction,
                Instruction::LandingPad { .. } | Instruction::CleanupPad { .. }
            )
        })
    });
    if has_landing_pad {
        let personality_symbol = scoop_lir::TargetEhSupportV1::ScoopPersonality
            .logical_symbol_for_target(module_ctx.profile.lir_target_profile());
        let personality = llvm.get_function(personality_symbol).unwrap_or_else(|| {
            llvm.add_function(
                personality_symbol,
                context.i32_type().fn_type(&[], true),
                None,
            )
        });
        llvm_function.set_personality_function(personality);
    }

    // All blocks up front so terminators can reference them in any order.
    let mut blocks = vec![None; function.blocks.len()];
    let entry_index = arena_index(function.entry);
    blocks[entry_index] =
        Some(context.append_basic_block(llvm_function, &function.blocks[function.entry].name));
    for (id, block) in function.blocks.iter() {
        let index = arena_index(id);
        if index != entry_index {
            blocks[index] = Some(context.append_basic_block(llvm_function, &block.name));
        }
    }
    let blocks: Vec<_> = blocks
        .into_iter()
        .map(|block| block.expect("every LIR block is created"))
        .collect();

    let return_slot = match function.execution.signature.result() {
        scoop_lir::AbiReturn::Indirect(_) => Some(
            llvm_function
                .get_nth_param(0)
                .expect("indirect-result function has its sret parameter")
                .into_pointer_value(),
        ),
        scoop_lir::AbiReturn::UnitVoid
        | scoop_lir::AbiReturn::ElidedZst(_)
        | scoop_lir::AbiReturn::Direct(_) => None,
    };
    let (unwind_root_sources, compiler_unwind_blocks) = compiler_unwind_plan(function);
    let mut runtime_scans = crate::callable_runtime_scans::CallableRuntimeScanEmitter::new(
        context,
        llvm,
        surface,
        runtime_scan_plan,
    );
    let mut root_scans = Vec::with_capacity(function.execution.call_targets.root_scans.len());
    for (_, scan) in function.execution.call_targets.root_scans.iter() {
        root_scans.push(
            runtime_scans
                .emit(scan)?
                .unwrap_or_else(|| crate::callable_runtime_scans::null_runtime_scan(context)),
        );
    }

    let mut emitter = FnEmitter {
        profile: module_ctx.profile,
        profile_counters,
        debug: debug.map(std::cell::RefCell::new),
        context,
        managed_address_space: module_ctx.managed_address_space,
        optimize_allocations: module_ctx.optimize_allocations,
        optimize_reference_writes: module_ctx.optimize_reference_writes,
        direct_array_regions: module_ctx.direct_array_regions,
        allocation_initialization_limit: module_ctx.allocation_initialization_limit,
        optimize_tlab_range: module_ctx.optimize_tlab_range,
        reuse_thread_addresses: module_ctx.reuse_thread_addresses,
        llvm,
        builder,
        function,
        llvm_function,
        current_block: function.entry,
        current_instruction: 0,
        entry_block: blocks[arena_index(function.entry)],
        llvm_blocks: &blocks,
        functions: module_ctx.functions,
        structs: module_ctx.structs,
        enums: module_ctx.enums,
        extern_functions: module_ctx.extern_functions,
        external_callables: module_ctx.external_callables,
        native_globals: module_ctx.native_globals,
        native_global_bridges: module_ctx.native_global_bridges,
        callback_bridges: module_ctx.callback_bridges,
        foreign_callback_families: module_ctx.foreign_callback_families,
        foreign_callback_bridges: module_ctx.foreign_callback_bridges,
        globals_arena: module_ctx.globals_arena,
        globals: module_ctx.globals,
        initialization_units: module_ctx.initialization_units,
        arrays: module_ctx.arrays,
        array_tds: module_ctx.array_tds,
        type_descriptors: module_ctx.type_descriptors,
        type_tds: module_ctx.type_tds,
        external_type_tds: module_ctx.external_type_tds,
        root_scans,
        runtime_scans,
        target_data: module_ctx.target_data,
        return_slot,
        allocas: HashMap::with_capacity(function.locals.len()),
        temps: HashMap::new(),
        direct_results: HashMap::new(),
        root_storage: HashMap::new(),
        interface_values: interface_values::StoredInterfaces::new(
            module_ctx.reuse_interface_values,
        ),
        unwind_root_sources,
        compiler_unwind_blocks,
        compiler_invoke_index: 0,
        allocation_index: 0,
        cached_poll_state: None,
        allocation_context_slot: None,
        task_context_slot_cache: None,
        allocation_addressed_locals: None,
        young_allocation: None,
        field_barrier: None,
    };

    // Bind coroutine places and incoming results, then let mem2reg
    // promote eligible activation-local allocas in the entry block.
    builder.position_at_end(blocks[arena_index(function.entry)]);
    emitter.allocate_locals()?;
    emitter.prepare_root_storage()?;
    emitter.initialize_debug_variables()?;
    if let Some((record, llvm_record)) = &emitter.profile_counters
        && record.has_dedicated_entry()
    {
        llvm_record.increment(builder, llvm_record.last_slot(), std::num::NonZeroU32::MIN)?;
    }
    let mut initialization_successors = None;
    let mut young_successors = HashMap::new();
    for block_id in function.reverse_postorder() {
        let block = &function.blocks[block_id];
        emitter.current_block = block_id;
        emitter.field_barrier = None;
        emitter.young_allocation = young_successors.remove(&block_id);
        emitter.interface_values.clear();
        builder.position_at_end(blocks[arena_index(block_id)]);
        // LLVM requires a landing pad to be the first instruction.
        for (index, instruction) in block.instructions.iter().enumerate() {
            if let Some(debug) = &emitter.debug {
                debug
                    .borrow_mut()
                    .set_location(builder, block.instructions.origin(index));
            }
            emitter.current_instruction = index;
            if matches!(
                instruction,
                Instruction::LandingPad { .. } | Instruction::CleanupPad { .. }
            ) && index != 0
            {
                return Err(CodegenError::internal(format!(
                    "landing pad @{}: must be the first instruction of block {}",
                    function.symbol(),
                    block.name
                )));
            }
            emitter.instruction(instruction)?;
            emitter.finish_debug_safepoint(instruction)?;
            for temp in instruction_temp_defs(instruction).into_iter().flatten() {
                emitter.sync_root_temp(temp)?;
                if let Some(debug) = &emitter.debug
                    && let Some(value) = emitter.temps.get(&temp)
                {
                    debug.borrow().value(
                        scoop_lir::DebugStorage::Temporary(temp),
                        *value,
                        None,
                        builder
                            .get_insert_block()
                            .expect("an emitted value has a block"),
                    );
                }
            }
        }
        emitter.current_instruction = block.instructions.len();
        if let Some(debug) = &emitter.debug {
            debug
                .borrow_mut()
                .set_location(builder, &block.terminator_origin);
        }
        match &block.terminator {
            Terminator::Invoke { site } => {
                emitter.young_allocation = None;
                emitter.emit_invoke_site(site)?;
                emitter.finish_debug_invoke(site)?;
                if let Some(temp) = site.result_temp()
                    && let Some(debug) = &emitter.debug
                    && let Some(value) = emitter.temps.get(&temp)
                {
                    debug.borrow().value(
                        scoop_lir::DebugStorage::Temporary(temp),
                        *value,
                        None,
                        builder.get_insert_block().expect("invoke continuation"),
                    );
                }
            }
            Terminator::Br(target) => {
                builder
                    .build_unconditional_branch(blocks[arena_index(*target)])
                    .map_err(|e| CodegenError::backend(format!("br @{}: {e}", block.name), e))?;
                if let Some(young) = emitter.young_allocation.take()
                    && arena_index(*target) > arena_index(block_id)
                    && initialization_successors
                        .get_or_insert_with(|| gc::single_predecessor_blocks(function))
                        .contains(target)
                {
                    young_successors.insert(*target, young);
                }
            }
            Terminator::CondBr {
                loop_unroll,
                weights,
                cond,
                then_block,
                else_block,
            } => {
                // LLVM integer values share one wrapper, so preserve the
                // logical LIR condition type before materializing it.
                let cond_ty = function.value_ty(module_ctx.globals_arena, *cond);
                if cond_ty != LirType::I1 {
                    return Err(CodegenError::internal(format!(
                        "cbr @{} has condition type {}, expected i1",
                        block.name,
                        cond_ty.dump()
                    )));
                }
                let cond = emitter.value(*cond)?.into_int_value();
                let branch = builder
                    .build_conditional_branch(
                        cond,
                        blocks[arena_index(*then_block)],
                        blocks[arena_index(*else_block)],
                    )
                    .map_err(|e| CodegenError::backend(format!("cbr @{}: {e}", block.name), e))?;
                if let Some(hint) = loop_unroll {
                    crate::profiling::set_reference_unroll(branch, *hint);
                }
                if let Some(weights) = weights {
                    set_branch_weights(context, branch, weights.iter().copied(), &block.name)?;
                }
            }
            Terminator::Switch {
                domain,
                weights,
                value,
                cases,
                otherwise,
            } => {
                let ty = function.value_ty(module_ctx.globals_arena, *value);
                let expected = match domain {
                    scoop_lir::SwitchDomain::Integer(kind) => kind.scalar_type(),
                    scoop_lir::SwitchDomain::EnumTag => {
                        LirType::MachineScalar(MachineScalarKind::EnumTag)
                    }
                };
                if ty != expected {
                    return Err(CodegenError::internal(format!(
                        "switch @{} requires integer bits or an enum tag, got {}",
                        block.name,
                        ty.dump()
                    )));
                }
                let value = emitter.value(*value)?.into_int_value();
                let int_type = value.get_type();
                let operands: Vec<_> = cases
                    .iter()
                    .map(|(bits, id)| (int_type.const_int(*bits, false), blocks[arena_index(*id)]))
                    .collect();
                let branch = builder
                    .build_switch(value, blocks[arena_index(*otherwise)], &operands)
                    .map_err(|e| {
                        CodegenError::backend(format!("switch @{}: {e}", block.name), e)
                    })?;
                if let Some(ordered) = weights
                    .as_ref()
                    .and_then(|w| w.ordered(cases.iter().map(|(bits, _)| *bits)))
                {
                    set_branch_weights(context, branch, ordered.into_iter().copied(), &block.name)?;
                }
            }
            Terminator::Return { value } => {
                let logical_result_ty =
                    function.execution.signature.result().logical_storage_type();
                match (value, logical_result_ty) {
                    (Some(value), Some(expected)) => {
                        let actual = function.value_ty(module_ctx.globals_arena, *value);
                        if &actual != expected {
                            return Err(CodegenError::internal(format!(
                                "ret @{} has value type {}, but function returns {}",
                                function.symbol(),
                                actual.dump(),
                                expected.dump()
                            )));
                        }
                    }
                    (None, Some(expected)) => {
                        return Err(CodegenError::internal(format!(
                            "ret @{} has no value, but function returns {}",
                            function.symbol(),
                            expected.dump()
                        )));
                    }
                    (Some(_), None) => {
                        return Err(CodegenError::internal(format!(
                            "ret @{} has a value, but function returns void",
                            function.symbol()
                        )));
                    }
                    (None, None) => {}
                }

                match function.execution.signature.result() {
                    scoop_lir::AbiReturn::UnitVoid | scoop_lir::AbiReturn::ElidedZst(_) => {
                        builder.build_return(None).map_err(|e| {
                            CodegenError::backend(format!("ret @{}: {e}", function.symbol()), e)
                        })?;
                    }
                    scoop_lir::AbiReturn::Direct(plan) => {
                        let value = emitter.value(value.expect("direct result was validated"))?;
                        let value = emitter.encode_direct_result(plan, value)?;
                        builder.build_return(Some(&value)).map_err(|e| {
                            CodegenError::backend(format!("ret @{}: {e}", function.symbol()), e)
                        })?;
                    }
                    scoop_lir::AbiReturn::Indirect(_) => {
                        let value = value.expect("indirect result was validated");
                        if !matches!(value, Value::Local(id) if matches!(function.locals[id].storage(), scoop_lir::LocalStorage::IncomingResult(_)))
                        {
                            let value = emitter.value(value)?;
                            let slot = emitter
                                .return_slot
                                .expect("indirect-result function has its sret parameter");
                            builder.build_store(slot, value).map_err(|e| {
                                CodegenError::backend(
                                    format!("ret slot @{}: {e}", function.symbol()),
                                    e,
                                )
                            })?;
                        }
                        builder.build_return(None).map_err(|e| {
                            CodegenError::backend(format!("ret @{}: {e}", function.symbol()), e)
                        })?;
                    }
                }
            }
            Terminator::Resume { exception } => {
                let exception_ty = function.value_ty(module_ctx.globals_arena, *exception);
                if exception_ty != LirType::ExceptionRecord {
                    return Err(CodegenError::internal(format!(
                        "resume @{} requires exception_record, got {}",
                        function.symbol(),
                        exception_ty.dump()
                    )));
                }
                let exception = emitter.value(*exception)?;
                builder.build_resume(exception).map_err(|e| {
                    CodegenError::backend(format!("resume @{}: {e}", function.symbol()), e)
                })?;
            }
            Terminator::WasmTry { .. } => {
                return Err(CodegenError::internal(
                    "engine-managed exception in native function".into(),
                ));
            }
            Terminator::Unreachable => {
                builder.build_unreachable().map_err(|e| {
                    CodegenError::backend(format!("unreachable @{}: {e}", function.symbol()), e)
                })?;
            }
        }
    }
    builder.unset_current_debug_location();
    emitter.runtime_scans.finish()
}

fn set_branch_weights<'ctx>(
    context: &'ctx Context,
    instruction: inkwell::values::InstructionValue<'ctx>,
    weights: impl Iterator<Item = u32>,
    name: &str,
) -> Result<(), CodegenError> {
    let int = context.i32_type();
    let mut items = vec![context.metadata_string("branch_weights").into()];
    items.extend(weights.map(|weight| {
        inkwell::values::BasicMetadataValueEnum::from(int.const_int(u64::from(weight), false))
    }));
    instruction
        .set_metadata(context.metadata_node(&items), context.get_kind_id("prof"))
        .map_err(|e| CodegenError::backend(format!("branch weights @{name}: {e}"), e))
}
