use super::*;

/// Apply the LLVM GC strategy from typed LIR and the frame policy from the
/// validated backend projection.
pub(crate) fn configure_function(
    context: &Context,
    function: FunctionValue<'_>,
    effect: GcEffect,
    profile: ValidatedBackendProfile,
) {
    function.add_attribute(
        AttributeLoc::Function,
        context.create_string_attribute("frame-pointer", profile.frame_pointer_attribute()),
    );
    if profile.disable_red_zone() {
        function.add_attribute(
            AttributeLoc::Function,
            context.create_enum_attribute(Attribute::get_named_enum_kind_id("noredzone"), 0),
        );
    }
    if effect == GcEffect::Managed {
        function.set_gc(GC_STRATEGY);
        function.add_attribute(
            AttributeLoc::Function,
            context.create_string_attribute(
                "disable-tail-calls",
                profile.disable_tail_calls_attribute(),
            ),
        );
    }
}

/// Keep the Managed CFG restrictions when enabling target-specific switch folding.
fn release_pipelines(fold_exhaustive: bool) -> (&'static str, &'static str) {
    macro_rules! pipelines {
        ($cfg:literal, $managed_cfg:literal) => {
            (
                concat!(
                    "sroa,mem2reg,instcombine<no-verify-fixpoint>,early-cse,reassociate,",
                    "constraint-elimination,correlated-propagation,sccp,instcombine<no-verify-fixpoint>,",
                    "gvn<no-scalar-pre;no-load-pre;no-split-backedge-load-pre>,bdce,memcpyopt,dse,adce,",
                    "early-cse<memssa>,unreachableblockelim,", $cfg,
                    ",loop-simplify,lcssa,loop-mssa(loop-rotate,licm,simple-loop-unswitch<nontrivial;trivial>),",
                    "loop(indvars),loop-load-elim,loop-unroll<O2;full-unroll-max=4;no-partial;no-peeling;no-profile-peeling;no-runtime;no-upperbound>,",
                    "loop-vectorize,slp-vectorizer,instcombine<no-verify-fixpoint>,", $cfg, ",dse,adce"
                ),
                // No PRE or backedge splitting: sites and root restores stay unique.
                concat!(
                    "sroa,mem2reg,instcombine<no-verify-fixpoint>,early-cse,reassociate,",
                    "constraint-elimination,correlated-propagation,sccp,instcombine<no-verify-fixpoint>,",
                    "gvn<no-scalar-pre;no-load-pre;no-split-backedge-load-pre>,bdce,memcpyopt,dse,adce,",
                    $managed_cfg, ",early-cse<memssa>,unreachableblockelim"
                ),
            )
        };
    }
    if fold_exhaustive {
        pipelines!(
            "simplifycfg<switch-to-lookup>",
            "simplifycfg<no-speculate-blocks;no-hoist-common-insts;no-sink-common-insts;switch-to-lookup>"
        )
    } else {
        pipelines!(
            "simplifycfg",
            "simplifycfg<no-speculate-blocks;no-hoist-common-insts;no-sink-common-insts>"
        )
    }
}

/// A reachable default can dominate the input distribution. Keep its normal
/// lowering. The SimplifyCFG options apply to every switch in a function.
fn has_only_exhaustive_switches(function: FunctionValue<'_>) -> bool {
    let mut found = false;
    for switch in function
        .get_basic_block_iter()
        .filter_map(|block| block.get_terminator())
        .filter(|term| term.get_opcode() == InstructionOpcode::Switch)
    {
        // LLVM switch operands start with the discriminator and default block.
        let first = switch
            .get_operand(1)
            .and_then(|operand| operand.block())
            .and_then(|block| block.get_first_instruction());
        if !first.is_some_and(|inst| inst.get_opcode() == InstructionOpcode::Unreachable) {
            return false;
        }
        found = true;
    }
    found
}

/// Run the qualified ordinary passes and retain their logical root identities.
pub(crate) fn optimize(
    module: &LlvmModule<'_>,
    machine: &TargetMachine,
    expected: &ExpectedSafepoints,
    profile: ValidatedBackendProfile,
) -> Result<(), CodegenError> {
    address_bits::protect(module, profile.managed_address_space_contract())?;
    let site_owners = expected
        .sites
        .values()
        .map(|site| site.function.as_str())
        .collect::<BTreeSet<_>>();
    for function in module.get_functions() {
        if function.count_basic_blocks() == 0 {
            continue;
        }
        let name = function.get_name().to_str().map_err(|error| {
            CodegenError::backend(format!("LLVM function name: {error}"), error)
        })?;
        let no_gc =
            expected.functions.get(name) == Some(&GcEffect::NoGc) && !site_owners.contains(name);
        if profile.optimization() == scoop_lir::OptimizationMode::Release {
            storage::promote(function)?;
        } else {
            aggregate_values::normalize_loads(
                function,
                &machine.get_target_data(),
                profile.managed_address_space_contract(),
            )?;
        }
        // Textual InstCombine enables a testing-only fixpoint check by default.
        // Use its normal bounded iteration policy in both release paths.
        let passes = match (profile.optimization(), no_gc) {
            (scoop_lir::OptimizationMode::Debug, _) => {
                "sroa,mem2reg,sccp,early-cse,instsimplify,unreachableblockelim"
            }
            (scoop_lir::OptimizationMode::Release, no_gc) => {
                let (ordinary, managed) = release_pipelines(
                    profile.tuning().fold_exhaustive_switches
                        && has_only_exhaustive_switches(function),
                );
                if no_gc { ordinary } else { managed }
            }
        };
        function
            .run_passes(passes, machine, PassBuilderOptions::create())
            .map_err(|error| {
                CodegenError::backend(
                    format!("ordinary LLVM lowering of `{name}` failed: {error}"),
                    error,
                )
            })?;
        if profile.optimization() == scoop_lir::OptimizationMode::Release && !no_gc {
            bounded_loops::optimize(function, machine, profile.tuning())?;
            // GVN/MemorySSA can make earlier dynamic bounds equal. Consume
            // those path constraints before finalizing roots and sites.
            finish_managed_optimization(function, machine)?;
        }
    }
    // The operation itself encodes the owner lookup. Always legalize
    // any that survived loop optimization, including in imported IR.
    crate::gc_regions::inline_array_queries(module, machine, profile.lir_target_profile())?;
    if profile.gc().cards.inline_group_test {
        crate::gc_card_groups::inline_fast_paths(module, machine)?;
    }
    aggregate_values::expose(module, profile.managed_address_space_contract())?;
    if profile.optimization() == scoop_lir::OptimizationMode::Release {
        finish_exposed_optimization(module, machine)?;
    }
    finalization::finalize(module, expected, profile)
}

/// Late field and query expansion can expose scalar path facts that machine
/// lowering would otherwise consume after the safepoint plan was frozen.
pub(super) fn finish_exposed_optimization(
    module: &LlvmModule<'_>,
    machine: &TargetMachine,
) -> Result<(), CodegenError> {
    for function in module.get_functions() {
        if function.count_basic_blocks() > 0
            && !unsafe { inkwell::llvm_sys::core::LLVMGetGC(function.as_value_ref()) }.is_null()
        {
            finish_managed_optimization(function, machine)?;
        }
    }
    Ok(())
}

pub(super) fn finish_managed_optimization(
    function: FunctionValue<'_>,
    machine: &TargetMachine,
) -> Result<(), CodegenError> {
    // SCCP can remove a predecessor after its predicate information was built.
    // Consume the newly known branch facts before freezing roots and sites.
    function
        .run_passes(
            "constraint-elimination,sccp,correlated-propagation,sccp,unreachableblockelim",
            machine,
            PassBuilderOptions::create(),
        )
        .map_err(|error| {
            CodegenError::backend(
                format!("final LLVM constraint cleanup failed: {error}"),
                error,
            )
        })
}

pub(crate) fn lower(
    module: &LlvmModule<'_>,
    machine: &TargetMachine,
    profile: ValidatedBackendProfile,
) -> Result<LoweredSafepoints, CodegenError> {
    module
        .run_passes(
            "rewrite-statepoints-for-gc",
            machine,
            PassBuilderOptions::create(),
        )
        .map_err(|error| {
            CodegenError::backend(format!("rewrite-statepoints-for-gc failed: {error}"), error)
        })?;
    address_bits::lower(module)?;
    // Instruction selection also simplifies terminal blocks. Finalize only
    // after that cleanup, so dead relocates before unreachable do not inflate
    // registration counts. Returning calls retain their call-duration roots.
    lowered::discard_terminal_relocations(module);
    crate::debug::finalize_values(module);
    match profile.gc().roots {
        crate::target::gc::Roots::Explicit => lowered::explicit_frames(module, profile),
        crate::target::gc::Roots::Machine {
            explicit_call_slots,
        } => Ok(lowered::finalize(module, explicit_call_slots)),
    }
}

#[cfg(test)]
pub(crate) fn rewrite(
    module: &LlvmModule<'_>,
    machine: &TargetMachine,
    expected: &ExpectedSafepoints,
    profile: ValidatedBackendProfile,
) -> Result<LoweredSafepoints, CodegenError> {
    optimize(module, machine, expected, profile)?;
    lower(module, machine, profile)
}
