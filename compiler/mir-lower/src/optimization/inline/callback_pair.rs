use std::collections::{HashMap, HashSet};

use super::{
    Choice, Context, Target, closures::KnownUse, exception_paths, flow, index, mir, policy, summary,
};
use crate::optimization::allocation::local_alias;
use crate::optimization::call;
use mir::optimization_report::{CallbackPairEstimate, InlineCost};

pub(super) struct Pair {
    pub estimate: CallbackPairEstimate,
    pub calls: Vec<Choice>,
}

impl Context<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn callback_pair(
        &self,
        known: &KnownUse,
        outer: Target,
        blocks: &[(mir::BlockId, mir::BasicBlock)],
        arguments: &[flow::ValueFacts],
        ancestry: &[Target],
        site: &policy::Site,
        ordinary: InlineCost,
        exceptions: &mut exception_paths::Effects<'_>,
        fresh_environment: impl FnOnce(usize, mir::ClosureClassId) -> bool,
    ) -> Option<Pair> {
        let KnownUse::Wrapper {
            parameter,
            class,
            invoke,
            sites,
        } = known
        else {
            return None;
        };
        let target = Target::Local(*invoke);
        // Both edges must be legal at their final nesting depth.
        if ancestry.len() >= 6 || outer == target || ancestry.contains(&target) {
            return None;
        }
        let wrapper = self.template(outer);
        let callback = self.template(target);
        let analysis =
            flow::Analysis::new(self.module, wrapper, self.types).with_arguments(arguments);
        let incoming = analysis.solve();
        let normal = hot_blocks(blocks, wrapper.body.entry);
        let mut cost = path_cost(self.module, wrapper, blocks, &normal);
        let mut complexity = summary::complexity(blocks);
        let mut invocation_benefit = 0;
        let mut capture_savings = Some(0);
        let mut calls = Vec::with_capacity(sites.len());
        for &(id, position) in sites {
            let position_in_blocks = blocks.binary_search_by_key(&id, |(id, _)| *id).ok()?;
            let block = &blocks[position_in_blocks].1;
            let mir::StatementKind::Call(effect) = &block.statements[position].kind else {
                return None;
            };
            let invoke = call(effect);
            if self.target(invoke) != Ok(target)
                || block.statements.get(position + 1).is_some_and(|s| {
                    matches!(s.kind, mir::StatementKind::PublishReleaseReady { .. })
                })
            {
                return None;
            }
            let mut state = incoming[index(id)].clone()?;
            for statement in &block.statements[..position] {
                analysis.statement(statement, &mut state);
            }
            let args: Vec<_> = invoke
                .args
                .iter()
                .map(|a| analysis.expression(a, &state))
                .collect();
            let child = self.specialized_blocks(target, &args, exceptions);
            let child_normal = hot_blocks(&child, callback.body.entry);
            let child_cost = path_cost(self.module, callback, &child, &child_normal);
            cost.size = cost.size + child_cost.size - policy::DIRECT_CALL;
            if normal.contains(&id) {
                cost.execution = cost.execution - policy::DIRECT_CALL + child_cost.execution;
            }
            complexity += summary::complexity(&child);
            let facts = self.summary(target, exceptions);
            let benefit = policy::DIRECT_CALL
                + facts.parameter_copies * 2
                + facts.savings(&self.module.structs, &child);
            // Mutually exclusive arms may invoke the same argument. Charge all
            // copies but only credit one invocation on a normal path.
            if normal.contains(&id) {
                invocation_benefit = invocation_benefit.max(benefit);
            }
            let env = callback.params.first()?.local;
            capture_savings = capture_savings.and_then(|best| {
                let reads = replaceable_captures(&child, env, *class, &child_normal)?;
                Some(if normal.contains(&id) {
                    best.max(reads)
                } else {
                    best
                })
            });
            calls.push(Choice {
                block: id,
                statement: position,
                callee: target,
                call: invoke.clone(),
                blocks: child,
            });
        }
        let environment_benefit = capture_savings
            .filter(|_| fresh_environment(*parameter, *class))
            .map_or(0, |reads| policy::ALLOCATION + reads);
        let region_growth = policy::regional_size(cost).max(1);
        let estimate = policy::assess(
            self.summary(outer, exceptions),
            cost,
            complexity,
            ordinary.benefit.simplification,
            invocation_benefit + environment_benefit,
            site,
        );
        Some(Pair {
            estimate: CallbackPairEstimate {
                cost: estimate,
                region_growth,
                invokes: calls.len(),
            },
            calls,
        })
    }
}

fn hot_blocks(
    blocks: &[(mir::BlockId, mir::BasicBlock)],
    entry: mir::BlockId,
) -> HashSet<mir::BlockId> {
    let by_id: HashMap<_, _> = blocks.iter().map(|(id, b)| (*id, b)).collect();
    let mut normal = HashSet::new();
    let mut pending = vec![entry];
    while let Some(id) = pending.pop() {
        if normal.insert(id) {
            match by_id[&id].terminator {
                mir::Terminator::Goto(next) => pending.push(next),
                mir::Terminator::Branch {
                    then_block,
                    else_block,
                    ..
                } => pending.extend([then_block, else_block]),
                _ => {}
            }
        }
    }
    let refs: Vec<_> = blocks.iter().map(|(id, block)| (*id, block)).collect();
    let cold = policy::cold_blocks(&refs);
    normal.retain(|id| !cold.contains(id));
    normal
}

fn path_cost(
    module: &mir::Module,
    function: &mir::Function,
    blocks: &[(mir::BlockId, mir::BasicBlock)],
    normal: &HashSet<mir::BlockId>,
) -> policy::Cost {
    let mut cost = policy::Cost {
        execution: 0,
        size: 0,
    };
    for (id, block) in blocks {
        let size = policy::block_cost(&module.structs, block);
        cost.size += size;
        // The regional size penalty already charges cold bytes.
        if normal.contains(id) {
            cost.execution += size;
        }
    }
    cost.with_parameters(&module.structs, function)
}

fn replaceable_captures(
    blocks: &[(mir::BlockId, mir::BasicBlock)],
    env: mir::LocalId,
    class: mir::ClosureClassId,
    normal: &HashSet<mir::BlockId>,
) -> Option<usize> {
    let (mut reads, mut captures, mut addressed) = (0, 0, false);
    let mut savings = 0;
    for (id, block) in blocks {
        mir::visit_block_exprs(block, &mut |expr| match &expr.kind {
            mir::ExprKind::Local(local) if *local == env => reads += 1,
            mir::ExprKind::AddressOf { local, .. } if *local == env => addressed = true,
            mir::ExprKind::ClosureCapture {
                closure,
                class: capture_class,
                ..
            } if *capture_class == class && local_alias(closure) == Some(env) => {
                captures += 1;
                if normal.contains(id) {
                    savings += policy::expression_cost(expr);
                }
            }
            _ => {}
        });
    }
    (!addressed && reads == captures).then_some(savings)
}
