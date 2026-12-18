//! Local optimizations over complete MIR, before output validation and LIR.

use mir::optimizer::{Calls, Escape, OptimizerPolicy};
use scoop_mir as mir;

mod allocation;
mod array_fields;
mod borrowed_values;
mod branch_weights;
mod cfg_threading;
mod constants;
mod copy_lengths;
mod dispatch;
mod enum_values;
mod field_readers;
mod flow;
mod graph;
mod inline;
mod interface_views;
mod intrinsics;
mod loops;
mod observation;
mod private_calls;
mod profile_counts;
mod receivers;
mod result_readers;
mod singleton_checks;
pub use receivers::ReceiverFeedback;
mod simplify;
mod snapshots;
mod strings;
mod switches;
mod value_fields;

/// Producer choices; they do not change entity or ABI identity.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MirOptimizationOptions<'a> {
    pub policy: OptimizerPolicy,
    pub optimize_cfg: bool,
    pub receivers: ReceiverFeedback<'a>,
    pub devirtualize: bool,
    pub inline: bool,
    pub allocation_elision: bool,
    pub interface_views: bool,
    pub coroutine_elision: bool,
    pub profile_optimizations: scoop_profile::ProfileOptimizations,
    pub poll_chunking: bool,
}

impl MirOptimizationOptions<'_> {
    pub const RELEASE: Self = Self::release(OptimizerPolicy::RELEASE);
    pub const fn release(policy: OptimizerPolicy) -> Self {
        Self {
            policy,
            optimize_cfg: true,
            receivers: ReceiverFeedback::Off,
            devirtualize: !matches!(policy.calls, Calls::Off),
            inline: matches!(policy.calls, Calls::Inline),
            allocation_elision: !matches!(policy.escape, Escape::Off),
            interface_views: !matches!(policy.escape, Escape::Off),
            coroutine_elision: !matches!(policy.escape, Escape::Off),
            profile_optimizations: scoop_profile::ProfileOptimizations::NONE,
            poll_chunking: policy.poll_interval() > 1,
        }
    }
}

pub(super) fn inline_suspend_calls(lowerer: &mut crate::Lowerer) {
    inline::inline_suspend_calls(lowerer);
}

#[cfg(test)]
pub(super) fn run(
    module: &mut mir::Module,
    selected: &mir::SelectedExternalMirSet,
    options: MirOptimizationOptions,
) -> (usize, bool) {
    run_to_limit(module, selected, options, options.policy.rounds())
}

#[cfg(test)]
pub(super) fn run_observed(
    module: &mut mir::Module,
    options: MirOptimizationOptions,
) -> mir::optimization_report::OptimizationReport {
    let mut report = mir::optimization_report::OptimizationReport::default();
    let selected = mir::SelectedExternalMirSet::empty(module.cone);
    let outcome = run_with_intrinsics(
        module,
        &selected,
        options,
        options.policy.rounds(),
        &Default::default(),
        Default::default(),
        Some(&mut report),
    );
    assert_eq!(outcome, (report.rounds, report.converged));
    report
}

pub(super) fn run_current(
    module: &mut mir::Module,
    selected: &mir::SelectedExternalMirSet,
    source: &scoop_hir::concrete::Module,
    options: MirOptimizationOptions,
    mut imported: crate::imported_bodies::ImportedBodies,
    report: Option<&mut mir::optimization_report::OptimizationReport>,
) -> (usize, bool) {
    let required = intrinsics::entries(module, source, std::mem::take(&mut imported.required));
    run_with_intrinsics(
        module,
        selected,
        options,
        options.policy.rounds(),
        &required,
        imported,
        report,
    )
}

/// Return the rounds used and whether an unchanged round was observed.
#[cfg(test)]
pub(super) fn run_to_limit(
    module: &mut mir::Module,
    selected: &mir::SelectedExternalMirSet,
    options: MirOptimizationOptions,
    limit: usize,
) -> (usize, bool) {
    run_with_intrinsics(
        module,
        selected,
        options,
        limit,
        &Default::default(),
        Default::default(),
        None,
    )
}

fn run_with_intrinsics(
    module: &mut mir::Module,
    selected: &mir::SelectedExternalMirSet,
    options: MirOptimizationOptions,
    limit: usize,
    required: &intrinsics::Entries,
    mut imported: crate::imported_bodies::ImportedBodies,
    report: Option<&mut mir::optimization_report::OptimizationReport>,
) -> (usize, bool) {
    let observer = report.map(|report| observation::Observer::new(report, options));
    let mut registry =
        crate::local_values::LocalValueRegistry::from_existing(&module.meta.local_values);
    let dispatch = std::mem::take(&mut imported.dispatch);
    let has_intrinsics = !required.is_empty();
    let mut inliner = (options.inline || has_intrinsics).then(|| {
        inline::Session::new(
            module,
            required.clone(),
            options.inline,
            options.allocation_elision,
            options.policy.inline_growth(),
            &imported,
        )
    });
    if has_intrinsics {
        intrinsics::normalize(
            module,
            selected,
            required,
            &dispatch,
            inliner.as_mut().unwrap(),
            &mut registry,
        );
    }
    if !options.devirtualize
        && !options.inline
        && !options.allocation_elision
        && !options.interface_views
        && !options.poll_chunking
        && !options.optimize_cfg
    {
        module.meta.local_values = registry.finish();
        if let Some(observer) = &observer {
            observer.finish((0, true));
        }
        return (0, true);
    }
    let mut outcome = (0, true);
    // Finish the ordinary release choices before feedback can spend growth.
    // The same session retains templates, ancestry and all previous charges.
    for feedback in [false, true] {
        if feedback {
            if !options.inline || module.meta.profiling.feedback.is_none() {
                break;
            }
            inliner
                .as_mut()
                .expect("ordinary inlining has a session")
                .enable_feedback();
        }
        let mut active = vec![true; module.functions.len()];
        let mut converged = false;
        for _ in 0..limit {
            outcome.0 += 1;
            if let Some(observer) = &observer {
                observer.round(outcome.0);
            }
            let mut changed = if options.devirtualize {
                let bodies = flow::ReturnBodies {
                    templates: inliner.as_ref().map(inline::Session::templates),
                    imported: &imported,
                    selected,
                    dispatch: &dispatch,
                };
                devirtualize(module, selected, &active, None, &dispatch, Some(bodies))
            } else {
                vec![false; active.len()]
            };
            if options.inline
                && let Some(inliner) = &mut inliner
            {
                for (changed, inlined) in changed.iter_mut().zip(inliner.run(
                    module,
                    selected,
                    &dispatch,
                    &active,
                    &mut registry,
                    observer.as_ref(),
                )) {
                    *changed |= inlined;
                }
            }
            if options.allocation_elision {
                for (changed, elided) in changed.iter_mut().zip(allocation::run(
                    module,
                    &active,
                    &mut registry,
                    observer.as_ref(),
                    inliner.as_ref(),
                )) {
                    *changed |= elided;
                }
            }
            if has_intrinsics {
                for (changed, normalized) in changed.iter_mut().zip(intrinsics::normalize(
                    module,
                    selected,
                    required,
                    &dispatch,
                    inliner.as_mut().unwrap(),
                    &mut registry,
                )) {
                    *changed |= normalized;
                }
            }
            if options.interface_views {
                for (changed, reused) in changed
                    .iter_mut()
                    .zip(interface_views::run(module, &active))
                {
                    *changed |= reused;
                }
            }
            if !changed.iter().any(|changed| *changed) {
                converged = true;
                break;
            }
            active = changed;
        }
        outcome.1 &= converged;
    }
    if options.devirtualize
        && options.receivers != ReceiverFeedback::Off
        && let Some(inliner) = &mut inliner
    {
        let active = receivers::run(
            module,
            selected,
            &dispatch,
            options.receivers,
            options.profile_optimizations.callable_targets,
            &mut registry,
            inliner,
        );
        if active.iter().any(|changed| *changed) {
            inliner.run(
                module,
                selected,
                &dispatch,
                &active,
                &mut registry,
                observer.as_ref(),
            );
            if has_intrinsics {
                intrinsics::normalize_selected(
                    module,
                    selected,
                    required,
                    &dispatch,
                    inliner,
                    &mut registry,
                    active,
                );
            }
        }
    }
    if options.allocation_elision {
        strings::run(module, observer.as_ref());
    }
    if options.inline {
        simplify::copies(module);
        enum_values::run(module);
    }
    if options.allocation_elision {
        if let Some(inliner) = &mut inliner {
            let first = module.functions.len();
            let rewritten = field_readers::run(
                module,
                inliner,
                &mut registry,
                options.policy.escape == Escape::Partial,
            );
            if module.functions.len() > first {
                let workers = (0..module.functions.len())
                    .map(|i| i >= first)
                    .collect::<Vec<_>>();
                inliner.run(
                    module,
                    selected,
                    &dispatch,
                    &workers,
                    &mut registry,
                    observer.as_ref(),
                );
                if has_intrinsics {
                    intrinsics::normalize_selected(
                        module,
                        selected,
                        required,
                        &dispatch,
                        inliner,
                        &mut registry,
                        workers,
                    );
                }
                allocation::run(
                    module,
                    &rewritten,
                    &mut registry,
                    observer.as_ref(),
                    Some(inliner),
                );
            }
        }
        if options.policy.escape == Escape::Partial {
            allocation::sink_conditional(
                module,
                &mut registry,
                observer.as_ref(),
                inliner.as_ref(),
            );
        }
        if let Some(inliner) = &mut inliner {
            result_readers::run(module, inliner, &mut registry);
        }
        snapshots::run(module, &mut registry);
        array_fields::run(module);
        value_fields::run(module, &mut registry);
        if let Some(inliner) = &mut inliner {
            borrowed_values::run(module, inliner, &mut registry);
        }
    }
    if options.optimize_cfg || options.poll_chunking {
        loops::run(
            module,
            &mut registry,
            options
                .poll_chunking
                .then(|| options.policy.poll_interval()),
            options.profile_optimizations,
            observer.as_ref(),
        );
    }
    if options.optimize_cfg {
        singleton_checks::run(module, selected);
        switches::run(module);
        if options.policy.thread_jumps {
            for (_, function) in module.functions.iter_mut() {
                cfg_threading::run(&mut function.body);
            }
        }
    }
    branch_weights::apply(module, observer.as_ref(), options.profile_optimizations);
    if options.profile_optimizations.copy_lengths {
        copy_lengths::apply(module);
    }
    profile_counts::apply(module, options.profile_optimizations.counter_layout);
    module.meta.local_values = registry.finish();
    if let Some(observer) = &observer {
        observer.finish(outcome);
    }
    outcome
}

struct Rewrite {
    function: mir::FunctionId,
    block: mir::BlockId,
    statement: usize,
    call: mir::Call,
}

fn devirtualize(
    module: &mut mir::Module,
    selected: &mir::SelectedExternalMirSet,
    active: &[bool],
    required: Option<&intrinsics::Entries>,
    dispatch: &crate::imported_bodies::InterfaceTargets,
    returns: Option<flow::ReturnBodies<'_>>,
) -> Vec<bool> {
    let types = flow::ModuleTypes::new(module);
    let mut rewrites = Vec::new();
    for (function_id, function) in module.functions.iter() {
        if !active[graph::index(function_id)]
            || !function.body.blocks.iter().any(|(_, block)| {
                block.statements.iter().any(|statement| {
                    matches!(&statement.kind, mir::StatementKind::Call(effect)
                    if !matches!(call(effect).target, mir::CallTarget::Direct(_)))
                })
            })
        {
            continue;
        }
        let mut analysis = flow::Analysis::new(module, function, types);
        if let Some(bodies) = returns {
            analysis.track_receiver_returns(bodies);
        }
        let incoming = analysis.solve();
        for (block_id, block) in function.body.blocks.iter() {
            let Some(mut state) = incoming[block_id.into_raw().into_u32() as usize].clone() else {
                continue;
            };
            for (statement_index, statement) in block.statements.iter().enumerate() {
                if let mir::StatementKind::Call(effect) = &statement.kind {
                    let call = call(effect);
                    let result = match effect {
                        mir::CallEffect::Unit(_) => &mir::Type::Unit,
                        mir::CallEffect::Value { destination, .. } => {
                            &function.body.locals[*destination].ty
                        }
                    };
                    if let Some(receiver) = call.target.receiver()
                        && let Some(replacement) = dispatch::direct_call(
                            module,
                            selected,
                            dispatch,
                            call,
                            result,
                            analysis.expression(receiver, &state).actual,
                        )
                    {
                        let mir::CallTarget::Direct(target) = replacement.target else {
                            unreachable!("dispatch resolution produces a direct call")
                        };
                        if required.is_some_and(|required| !required.contains(module, target)) {
                            analysis.statement(statement, &mut state);
                            continue;
                        }
                        rewrites.push(Rewrite {
                            function: function_id,
                            block: block_id,
                            statement: statement_index,
                            call: replacement,
                        });
                    }
                }
                analysis.statement(statement, &mut state);
            }
        }
    }
    let mut changed = vec![false; module.functions.len()];
    for rewrite in rewrites {
        changed[graph::index(rewrite.function)] = true;
        let statement = &mut module.functions[rewrite.function].body.blocks[rewrite.block]
            .statements[rewrite.statement];
        let mir::StatementKind::Call(effect) = &mut statement.kind else {
            unreachable!("only existing calls are rewritten")
        };
        let call = match effect {
            mir::CallEffect::Unit(call) | mir::CallEffect::Value { call, .. } => call,
        };
        *call = rewrite.call;
    }
    changed
}

fn statement_call_mut(statement: &mut mir::Statement) -> Option<&mut mir::Call> {
    match &mut statement.kind {
        mir::StatementKind::Call(
            mir::CallEffect::Unit(call) | mir::CallEffect::Value { call, .. },
        ) => Some(call),
        _ => None,
    }
}

fn call(effect: &mir::CallEffect) -> &mir::Call {
    effect.call()
}
