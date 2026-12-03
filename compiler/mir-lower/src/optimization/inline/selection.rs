//! Spend bounded region growth on deeper loops before colder call sites.

use std::cell::OnceCell;
use std::cmp::Reverse;
use std::collections::HashSet;

use super::{
    Choice, Context, Target, class_fields, closures, exception_paths, flow, index, mir, policy,
    summary,
};
use crate::optimization::allocation::InlineReceivers;
use crate::optimization::poll_chunks::CallRanges;
use mir::optimization_report::{
    InlineCost, InlineEstimate, InlineHeatSource, InlineOutcome, InlineProjection,
    OptimizationDecision, OptimizationSite,
};

impl Context<'_, '_> {
    pub(super) fn choose(
        &self,
        function_id: mir::FunctionId,
        function: &mir::Function,
        ancestry: &[Vec<Target>],
        growth: &mut policy::Growth,
    ) -> Vec<super::Selected> {
        let analysis = flow::Analysis::new(self.module, function, self.types);
        let incoming = analysis.solve();
        let heats = policy::heats(&function.body);
        let mut caller_size = policy::function_cost(&self.module.structs, function).size;
        let mut reads = HashSet::new();
        for (_, block) in function.body.blocks.iter() {
            mir::visit_block_exprs(block, &mut |expr| {
                if let mir::ExprKind::Local(local) | mir::ExprKind::AddressOf { local, .. } =
                    expr.kind
                {
                    reads.insert(local);
                }
            });
        }
        let mut order = function
            .body
            .blocks
            .iter()
            .map(|(id, _)| id)
            .collect::<Vec<_>>();
        if self.ordinary {
            order.sort_by_key(|&id| {
                let heat = heats[index(id)];
                Reverse(heat.numerator * 8 / heat.denominator)
            });
        }
        let mut choices = Vec::new();
        let receivers = OnceCell::new();
        let receiver_uses = OnceCell::new();
        let has_loop = heats.iter().any(|heat| heat.loop_depth != 0);
        let ranges = OnceCell::new();
        let mut exceptions = exception_paths::Effects::new(
            self.module,
            self.selected,
            self.dispatch,
            self.imported,
            self.types,
        );
        for block_id in order {
            let block = &function.body.blocks[block_id];
            if self.ordinary && ancestry[index(block_id)].len() > 6 {
                self.observe_skipped_block(
                    function_id,
                    block_id,
                    block,
                    &ancestry[index(block_id)],
                    InlineOutcome::Depth,
                );
                continue;
            }
            let Some(mut state) = incoming[index(block_id)].clone() else {
                continue;
            };
            for (statement_index, statement) in block.statements.iter().enumerate() {
                if let mir::StatementKind::Call(effect) = &statement.kind {
                    let site = policy::Site {
                        heat: heats[index(block_id)],
                        caller_size,
                        result_used: match effect {
                            mir::CallEffect::Value { destination, .. } => {
                                reads.contains(destination)
                            }
                            mir::CallEffect::Unit(_) => false,
                        },
                    };
                    let remaining = growth.remaining(site.heat);
                    let resolved = self
                        .ordinary
                        .then(|| exceptions.resolve(function, effect, &analysis, &state))
                        .flatten();
                    let call = resolved
                        .as_ref()
                        .unwrap_or_else(|| crate::optimization::call(effect));
                    let record = |outcome, estimate| {
                        if let Some(observer) = self.observer {
                            observer.record(
                                OptimizationSite {
                                    function: function_id,
                                    block: block_id,
                                    statement: statement_index,
                                    span: statement.span,
                                    inline_path: ancestry[index(block_id)]
                                        .iter()
                                        .map(|t| t.callee())
                                        .collect(),
                                },
                                OptimizationDecision::Inline {
                                    target: crate::optimization::observation::call_target(
                                        &call.target,
                                    ),
                                    outcome,
                                    estimate,
                                },
                            );
                        }
                    };
                    // Keep release publication adjacent to its outer initializer.
                    let publishes_release =
                        block
                            .statements
                            .get(statement_index + 1)
                            .is_some_and(|next| {
                                matches!(next.kind, mir::StatementKind::PublishReleaseReady { .. })
                            });
                    let target = if publishes_release {
                        Err(InlineOutcome::ReleasePublication)
                    } else {
                        self.target(call).and_then(|callee| {
                            if ancestry[index(block_id)].contains(&callee) {
                                Err(InlineOutcome::RecursiveExpansion)
                            } else {
                                Ok(callee)
                            }
                        })
                    };
                    if let Ok(callee) = target {
                        if self.ordinary && remaining == 0 && !self.required(callee) {
                            record(InlineOutcome::GrowthExhausted, None);
                            analysis.statement(statement, &mut state);
                            continue;
                        }
                        if self.ordinary || self.required(callee) {
                            let arguments = call
                                .args
                                .iter()
                                .map(|argument| analysis.expression(argument, &state))
                                .collect::<Vec<_>>();
                            let source = self.template(callee);
                            let facts = self.summary(callee, &exceptions);
                            let mut blocks =
                                self.specialized_blocks(callee, &arguments, &mut exceptions);
                            let cost = policy::blocks_cost(
                                &self.module.structs,
                                blocks.iter().map(|(id, block)| (*id, block)),
                            )
                            .with_parameters(&self.module.structs, source);
                            let assess = |cost: policy::Cost, blocks: &[_], projection| {
                                policy::assess(
                                    facts,
                                    cost,
                                    summary::complexity(blocks),
                                    facts.savings(&self.module.structs, blocks),
                                    projection,
                                    &site,
                                )
                            };
                            let mut ordinary = assess(cost, &blocks, 0);
                            if !self.required(callee)
                                && !accepted(ordinary, remaining)
                                && site.heat.loop_depth != 0
                                && facts.array_access
                                && let Some(specialized) = ranges
                                    .get_or_init(|| CallRanges::new(self.module, function))
                                    .blocks(
                                        self.module,
                                        (block_id, statement_index),
                                        call,
                                        source,
                                        &blocks,
                                    )
                            {
                                ordinary = assess(
                                    policy::blocks_cost(
                                        &self.module.structs,
                                        specialized.iter().map(|(id, block)| (*id, block)),
                                    )
                                    .with_parameters(&self.module.structs, source),
                                    &specialized,
                                    0,
                                );
                                blocks = specialized;
                            }
                            if self.ordinary
                                && has_loop
                                && ordinary.growth <= remaining
                                && ordinary.weighted_benefit < ordinary.penalty
                                && let mir::CallEffect::Value { destination, .. } = effect
                                && let Some(savings) = receiver_uses
                                    .get_or_init(|| {
                                        super::receiver_uses::ReceiverUses::new(function, &heats)
                                    })
                                    .savings(
                                        self,
                                        function,
                                        *destination,
                                        site.heat,
                                        source,
                                        &arguments,
                                    )
                            {
                                ordinary.benefit.loop_dispatch = savings;
                                ordinary.weighted_benefit =
                                    policy::weighted_benefit(ordinary.benefit, site.heat);
                            }
                            let known = (!self.required(callee) && self.ordinary)
                                .then(|| {
                                    closures::known_use(
                                        self.module,
                                        callee,
                                        source,
                                        &blocks,
                                        &arguments,
                                    )
                                })
                                .flatten();
                            let pair = known.as_ref().and_then(|known| {
                                self.callback_pair(
                                    known,
                                    callee,
                                    &blocks,
                                    &arguments,
                                    &ancestry[index(block_id)],
                                    &site,
                                    ordinary,
                                    &mut exceptions,
                                    |parameter, class| {
                                        self.allocation_elision
                                            && receivers
                                                .get_or_init(|| {
                                                    InlineReceivers::new(self.module, function)
                                                })
                                                .as_ref()
                                                .is_some_and(|r| {
                                                    r.closure_allocation(
                                                        &call.args[parameter],
                                                        class,
                                                    )
                                                })
                                    },
                                )
                            });
                            let pair_estimate = pair.as_ref().map(|p| p.estimate);
                            let mut callbacks = Vec::new();
                            let mut projection = InlineProjection::NotAttempted;
                            let (selected, outcome) = if self.required(callee) {
                                (Some(ordinary), InlineOutcome::Required)
                            } else if let Some(pair) = pair.filter(|p| {
                                p.estimate.cost.weighted_benefit >= p.estimate.cost.penalty
                                    && p.estimate.cost.growth <= growth.caller_remaining()
                                    && p.estimate.region_growth
                                        <= growth.region_remaining(site.heat)
                            }) {
                                callbacks = pair.calls;
                                (Some(pair.estimate.cost), InlineOutcome::ClosurePair)
                            } else if accepted(ordinary, remaining) {
                                (Some(ordinary), InlineOutcome::Inlined)
                            } else if ordinary.growth <= remaining && known.is_some() {
                                (Some(ordinary), InlineOutcome::KnownClosure)
                            } else if self.allocation_elision
                                && source
                                    .params
                                    .first()
                                    .is_some_and(|p| matches!(p.ty, mir::Type::Class(_)))
                            {
                                let projected = receivers
                                    .get_or_init(|| InlineReceivers::new(self.module, function))
                                    .as_ref()
                                    .and_then(|receivers| {
                                        class_fields::cost(
                                            self.module,
                                            function,
                                            call,
                                            source,
                                            &blocks,
                                            receivers,
                                        )
                                    })
                                    .map(|cost| {
                                        assess(
                                            cost,
                                            &blocks,
                                            ordinary.execution.saturating_sub(cost.execution),
                                        )
                                    });
                                projection = projected.map_or(
                                    InlineProjection::Unproven,
                                    InlineProjection::Estimated,
                                );
                                if let Some(cost) =
                                    projected.filter(|cost| accepted(*cost, remaining))
                                {
                                    (Some(cost), InlineOutcome::ClassFields)
                                } else {
                                    (None, rejected(projected.unwrap_or(ordinary), remaining))
                                }
                            } else {
                                (None, rejected(ordinary, remaining))
                            };
                            let (selected, outcome) = if selected.is_none()
                                && source.inline_hint
                                && !matches!(site.heat.source, InlineHeatSource::ColdExit)
                                && ordinary.growth <= remaining
                                && ordinary.weighted_benefit * 2
                                    >= policy::regional_size(policy::Cost {
                                        size: ordinary.size,
                                        execution: ordinary.execution,
                                    }) + 2 * ordinary.complexity
                            {
                                (Some(ordinary), InlineOutcome::InlineHint)
                            } else {
                                (selected, outcome)
                            };
                            if self.observer.is_some() {
                                record(
                                    outcome,
                                    Some(Box::new(InlineEstimate {
                                        inline_hint: source.inline_hint,
                                        original_execution: facts.original.execution,
                                        original_size: facts.original.size,
                                        baseline_execution: facts.baseline.execution,
                                        baseline_size: facts.baseline.size,
                                        ordinary,
                                        projection,
                                        callback_pair: pair_estimate,
                                        remaining_growth: remaining,
                                        region_remaining_growth: growth.region_remaining(site.heat),
                                        caller_remaining_growth: growth.caller_remaining(),
                                        in_loop: site.heat.loop_depth != 0,
                                        heat: site.heat,
                                        caller_size: site.caller_size,
                                        result_used: site.result_used,
                                        constant_arguments: arguments
                                            .iter()
                                            .filter(|a| a.constant.is_some())
                                            .count(),
                                        exact_arguments: arguments
                                            .iter()
                                            .filter(|a| a.actual != flow::ActualType::Unknown)
                                            .count(),
                                    })),
                                );
                            }
                            if let Some(cost) = selected {
                                if !self.required(callee) {
                                    if let Some(pair) =
                                        pair_estimate.filter(|_| !callbacks.is_empty())
                                    {
                                        growth.charge_region(
                                            cost.growth,
                                            pair.region_growth,
                                            site.heat,
                                        );
                                    } else {
                                        growth.charge(cost.growth, site.heat);
                                    }
                                    caller_size += cost.net_growth;
                                }
                                choices.push(super::Selected {
                                    outer: Choice {
                                        block: block_id,
                                        statement: statement_index,
                                        callee,
                                        call: call.clone(),
                                        blocks,
                                    },
                                    callbacks,
                                });
                            }
                        }
                    } else if let Err(reason) = target {
                        record(reason, None);
                    }
                }
                analysis.statement(statement, &mut state);
            }
        }
        // Applying independent choices still follows their original positions.
        choices.sort_unstable_by_key(|selected| {
            (index(selected.outer.block), selected.outer.statement)
        });
        choices
    }

    fn observe_skipped_block(
        &self,
        function: mir::FunctionId,
        block_id: mir::BlockId,
        block: &mir::BasicBlock,
        ancestry: &[Target],
        outcome: InlineOutcome,
    ) {
        let Some(observer) = self.observer else {
            return;
        };
        for (statement, node) in block.statements.iter().enumerate() {
            if let mir::StatementKind::Call(effect) = &node.kind {
                observer.record(
                    OptimizationSite {
                        function,
                        block: block_id,
                        statement,
                        span: node.span,
                        inline_path: ancestry.iter().map(|t| t.callee()).collect(),
                    },
                    OptimizationDecision::Inline {
                        target: crate::optimization::observation::call_target(
                            &crate::optimization::call(effect).target,
                        ),
                        outcome,
                        estimate: None,
                    },
                );
            }
        }
    }
}

fn accepted(cost: InlineCost, remaining: usize) -> bool {
    cost.growth <= remaining && cost.weighted_benefit >= cost.penalty
}

fn rejected(cost: InlineCost, remaining: usize) -> InlineOutcome {
    if cost.growth > remaining {
        InlineOutcome::CallerGrowth
    } else {
        InlineOutcome::Profitability
    }
}
