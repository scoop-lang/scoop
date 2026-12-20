use super::*;

pub(super) struct CallableCodePlan {
    pub safepoints: BTreeMap<u64, usize>,
    pub has_unwind: bool,
}

pub(super) struct PreparedCallableModule<'ctx> {
    pub llvm: LlvmModule<'ctx>,
    pub lowered: statepoint::LoweredSafepoints,
    pub has_unwind: bool,
    pub owner: inkwell::values::FunctionValue<'ctx>,
    pub gc_map: Option<GlobalValue<'ctx>>,
}

pub(super) fn prepare_non_callable_strong_llvm_module<
    'ctx,
    D: scoop_lir::StrongDescriptorReference,
    C: Clone,
    I: Clone,
>(
    context: &'ctx Context,
    module: &Module,
    production: &scoop_lir::ConeProductionSection<D, C, I>,
    machine: &TargetMachine,
    profile: ValidatedBackendProfile,
    expected_safepoints: &statepoint::ExpectedSafepoints,
) -> Result<LlvmModule<'ctx>, CodegenError> {
    let symbol_plans = crate::symbol_plan::SymbolPlanIndex::new(production.canonical_definitions());
    let (llvm, ()) = emit_llvm_module_with_surface(
        context,
        module,
        production.canonical_definitions(),
        &symbol_plans,
        production
            .registration_production()
            .callables()
            .runtime_scans(),
        machine,
        profile,
        StrongObjectEmissionSelection::NonCallable,
        &GlobalReferences::all(module),
        |context, llvm, _, bounds_message, array_size_message| {
            let emitted_initialization_units =
                runtime_metadata_v1::emit_strong_runtime_metadata_v1(
                    context,
                    llvm,
                    profile,
                    production,
                    bounds_message,
                    array_size_message,
                )?;
            let initialization_units =
                initialization_unit_globals(module, &emitted_initialization_units)?;
            Ok(((), initialization_units))
        },
    )?;

    optimize_and_lower_module(&llvm, machine, profile, expected_safepoints)?;
    Ok(llvm)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn prepare_callable_strong_llvm_module<'ctx, D, C, I>(
    context: &'ctx Context,
    module: &Module,
    production: &scoop_lir::ConeProductionSection<D, C, I>,
    symbol_plans: &crate::symbol_plan::SymbolPlanIndex,
    machine: &TargetMachine,
    profile: ValidatedBackendProfile,
    expected: &statepoint::ExpectedSafepoints,
    function: &Function,
    declarations: &ConeDeclarations,
) -> Result<PreparedCallableModule<'ctx>, CodegenError> {
    let body = function.execution.callable_body.id();
    let references = GlobalReferences::for_function(module, function, declarations);
    let (llvm, ()) = emit_llvm_module_with_surface(
        context,
        module,
        production.canonical_definitions(),
        symbol_plans,
        production
            .registration_production()
            .callables()
            .runtime_scans(),
        machine,
        profile,
        StrongObjectEmissionSelection::CallableBody(function),
        &references,
        |context, llvm, _, _, _| {
            Ok((
                runtime_metadata_v1::emit_callable_metadata_v1(
                    context, llvm, profile, production, body,
                )?,
                declare_initialization_unit_globals(
                    context,
                    llvm,
                    &declarations.initialization_units,
                    &references.initialization_units,
                )?,
            ))
        },
    )?;
    if !module.target.meta.profile_bodies.is_empty() {
        crate::profiling::lower_counters(&llvm, machine);
    }
    statepoint::optimize(&llvm, machine, expected, profile)?;
    let has_unwind = prune_unused_personalities(&llvm)
        && profile.lir_target_profile().exception_model()
            != scoop_lir::TargetExceptionModelV1::Explicit;
    let safepoints = statepoint::lower(&llvm, machine, profile)?;
    let gc_map =
        runtime_metadata_v1::bind_callable_gc_map(context, &llvm, production, body, &safepoints)?;
    if profile.lir_target_profile().native_object_format() == scoop_lir::NativeObjectFormat::Coff64
    {
        llvm.run_passes(
            "globaldce",
            machine,
            inkwell::passes::PassBuilderOptions::create(),
        )
        .map_err(|error| {
            CodegenError::backend(format!("COFF declaration cleanup: {error}"), error)
        })?;
        crate::coff_llvm::prepare(&llvm, symbol_plans)?;
    }
    if profile.lir_target_profile().native_object_format().is_elf() {
        symbol_plans.prepare_callable(&llvm, machine)?;
        if !module.target.meta.profile_bodies.is_empty() {
            crate::profiling::associate_elf_callable_record(&llvm, function.symbol())?;
        }
    }
    let owner = llvm.get_function(function.symbol()).ok_or_else(|| {
        CodegenError::internal(format!("missing emitted callable {}", function.symbol()))
    })?;
    Ok(PreparedCallableModule {
        llvm,
        owner,
        gc_map,
        lowered: safepoints,
        has_unwind,
    })
}

fn optimize_and_lower_module(
    llvm: &LlvmModule<'_>,
    machine: &TargetMachine,
    profile: ValidatedBackendProfile,
    expected_safepoints: &statepoint::ExpectedSafepoints,
) -> Result<(), CodegenError> {
    if llvm.get_function("llvm.instrprof.increment").is_some() {
        crate::profiling::lower_counters(llvm, machine);
    }
    statepoint::optimize(llvm, machine, expected_safepoints, profile)?;
    // Static metadata contains no collecting code. Keep explicit-frame
    // targets' global aliases intact until the final member is partitioned.
    if profile
        .lir_target_selection()
        .backend()
        .contract()
        .stack_roots
        == scoop_lir::StackRoots::ExplicitFrames
    {
        return Ok(());
    }
    statepoint::lower(llvm, machine, profile).map(|_| ())
}

/// Remove empty personality metadata after ordinary optimization deletes invokes.
fn prune_unused_personalities(module: &LlvmModule<'_>) -> bool {
    use inkwell::values::{AsValueRef, InstructionOpcode};
    let mut has_unwind = false;
    for function in module.get_functions() {
        if function.get_basic_blocks().iter().any(|block| {
            block
                .get_instructions()
                .any(|instruction| instruction.get_opcode() == InstructionOpcode::Invoke)
        }) {
            has_unwind = true;
        } else if function.get_personality_function().is_some() {
            // SAFETY: this function has no remaining local unwind edges.
            unsafe {
                inkwell::llvm_sys::core::LLVMSetPersonalityFn(
                    function.as_value_ref(),
                    std::ptr::null_mut(),
                );
            }
        }
    }
    has_unwind
}
