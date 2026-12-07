//! Profile only dynamic method calls that survived the ordinary optimization rounds.

use std::{cmp::Reverse, collections::BTreeMap};

use super::{call, dispatch, flow::ActualType, graph::index, inline, mir};
use crate::{imported_bodies::InterfaceTargets, local_values::LocalValueRegistry};
use scoop_identity::{
    CallableMaterialization, RuntimeTypeId, StructuralDefinitionSiteRole, SyntheticLocalRole,
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ReceiverFeedback<'a> {
    #[default]
    Off,
    Collect,
    Use(&'a [(u64, u64, u64)]),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Prediction {
    receiver: u64,
    hits: u128,
    total: u128,
}

impl Prediction {
    fn dominant(self) -> bool {
        self.hits >= self.total - self.total / 10
    }

    fn weights(self) -> [u32; 2] {
        let misses = self.total - self.hits;
        let scale = self.hits.max(misses).div_ceil(u128::from(u32::MAX));
        [self.hits, misses].map(|count| count.div_ceil(scale).max(1) as u32)
    }
}

fn predictions(rows: &[(u64, u64, u64)]) -> BTreeMap<u64, Vec<Prediction>> {
    let mut counts = BTreeMap::<u64, BTreeMap<u64, u128>>::new();
    for &(site, ty, count) in rows {
        *counts.entry(site).or_default().entry(ty).or_default() += u128::from(count);
    }
    counts
        .into_iter()
        .filter_map(|(site, types)| {
            let total: u128 = types.values().sum();
            let candidates: Vec<_> = types
                .into_iter()
                .filter(|&(_, hits)| hits >= 32 && hits >= total.div_ceil(4))
                .map(|(receiver, hits)| Prediction {
                    receiver,
                    hits,
                    total,
                })
                .collect();
            (!candidates.is_empty()).then_some((site, candidates))
        })
        .collect()
}

fn site_key(owner: &[u8], span: scoop_identity::SourceSpan, ordinal: u64) -> u64 {
    let mut bytes = owner.to_vec();
    bytes.extend_from_slice(&span.start_byte().to_le_bytes());
    bytes.extend_from_slice(&span.end_byte().to_le_bytes());
    bytes.extend_from_slice(&ordinal.to_le_bytes());
    let digest = scoop_wire::sha256(&bytes);
    u64::from_le_bytes(digest.as_array()[..8].try_into().unwrap())
}

enum Action {
    Count(u64),
    Promote {
        weights: [u32; 2],
        class: mir::ClassId,
        target: mir::DispatchCallee,
        receiver_ty: mir::Type,
        unbox: bool,
    },
}

struct Rewrite {
    function: mir::FunctionId,
    owner: CallableMaterialization,
    block: mir::BlockId,
    position: usize,
    action: Action,
}

pub(super) fn run(
    module: &mut mir::Module,
    selected: &mir::SelectedExternalMirSet,
    dispatch_targets: &InterfaceTargets,
    feedback: ReceiverFeedback<'_>,
    registry: &mut LocalValueRegistry,
    inliner: &mut inline::Session,
) -> Vec<bool> {
    let mut promoted = vec![false; module.functions.len()];
    let mut classes = BTreeMap::new();
    let predictions = match feedback {
        ReceiverFeedback::Use(rows) => {
            let predicted = predictions(rows);
            if predicted.is_empty() {
                return promoted;
            }
            for (class, _) in module.classes.iter() {
                if let Some(entry) = module.meta.source_exact_types.get(&mir::Type::Class(class)) {
                    let id = RuntimeTypeId::derive(entry.identity_record().id())
                        .expect("exact type runtime projection");
                    classes.insert(id.get(), class);
                }
            }
            predicted
        }
        ReceiverFeedback::Collect => BTreeMap::new(),
        ReceiverFeedback::Off => return promoted,
    };
    let mut rewrites = Vec::new();
    for (id, function) in module.functions.iter() {
        let Some(owner) = inline::owner(module, id) else {
            continue;
        };
        let mut key = module.cone.as_array().to_vec();
        key.extend(scoop_wire::encode(&owner).expect("callable materialization encoding"));
        let mut ordinal = 0;
        for (block, body) in function.body.blocks.iter() {
            for (position, statement) in body.statements.iter().enumerate() {
                let mir::StatementKind::Call(effect) = &statement.kind else {
                    continue;
                };
                let call = call(effect);
                if !matches!(
                    call.target,
                    mir::CallTarget::Virtual { .. } | mir::CallTarget::Interface { .. }
                ) {
                    continue;
                }
                let site = site_key(&key, statement.span, ordinal);
                ordinal += 1;
                let action = if feedback == ReceiverFeedback::Collect {
                    Action::Count(site)
                } else {
                    let Some(candidates) = predictions.get(&site) else {
                        continue;
                    };
                    let result = match effect {
                        mir::CallEffect::Unit(_) => &mir::Type::Unit,
                        mir::CallEffect::Value { destination, .. } => {
                            &function.body.locals[*destination].ty
                        }
                    };
                    let choice = candidates
                        .iter()
                        .filter_map(|&prediction| {
                            let class = *classes.get(&prediction.receiver)?;
                            let (target, receiver_ty, unbox) = dispatch::resolve(
                                module,
                                selected,
                                dispatch_targets,
                                call,
                                result,
                                ActualType::Class(class),
                            )?;
                            let cost = inliner.guarded_leaf_cost(module, target);
                            if !prediction.dominant() && cost.is_none() {
                                return None;
                            }
                            let rank = (Reverse(prediction.hits), cost.unwrap_or(usize::MAX));
                            Some((
                                rank,
                                Action::Promote {
                                    weights: prediction.weights(),
                                    class,
                                    target,
                                    receiver_ty,
                                    unbox,
                                },
                            ))
                        })
                        .min_by_key(|(rank, _)| *rank);
                    let Some((_, action)) = choice else { continue };
                    promoted[index(id)] = true;
                    action
                };
                rewrites.push(Rewrite {
                    function: id,
                    owner,
                    block,
                    position,
                    action,
                });
            }
        }
    }
    for rewrite in rewrites.into_iter().rev() {
        let body = &mut module.functions[rewrite.function].body;
        apply(body, rewrite, registry, inliner);
    }
    promoted
}

fn apply(
    body: &mut mir::Body,
    rewrite: Rewrite,
    registry: &mut LocalValueRegistry,
    inliner: &mut inline::Session,
) {
    let Rewrite {
        function,
        owner,
        block,
        position,
        action,
    } = rewrite;
    let statement = &mut body.blocks[block].statements[position];
    let origin = statement.debug_origin.clone();
    let span = statement.span;
    let mir::StatementKind::Call(effect) = &mut statement.kind else {
        unreachable!("selected dispatch")
    };
    let (call, destination) = match effect {
        mir::CallEffect::Value { call, destination } => (call, Some(*destination)),
        mir::CallEffect::Unit(call) => (call, None),
    };
    let receiver = call.target.receiver_mut().unwrap();
    let ty = receiver.ty.clone();
    let local = body.locals.alloc(mir::Local {
        name: "$dispatch.receiver".into(),
        ty: ty.clone(),
        mutable: false,
        debug_variable: Default::default(),
    });
    registry.record_generated_local(
        function,
        local,
        owner,
        StructuralDefinitionSiteRole::SyntheticValue,
        SyntheticLocalRole::Temporary,
    );
    let value = mir::Expr::local(local, ty);
    let init = std::mem::replace(receiver, value.clone());
    let stmt = |kind| mir::Statement {
        debug_origin: origin.clone(),
        span,
        kind,
    };
    let capture = stmt(mir::StatementKind::ValDecl { local, init });
    let observe = |operation, result| {
        mir::Expr::new(
            result,
            mir::ExprKind::ReceiverClass {
                operand: Box::new(value.clone()),
                operation,
            },
        )
    };
    match action {
        Action::Count(site) => {
            body.blocks[block].statements.splice(
                position..position,
                [
                    capture,
                    stmt(mir::StatementKind::Expr(observe(
                        mir::ReceiverClassOperation::Record(site),
                        mir::Type::Unit,
                    ))),
                ],
            );
        }
        Action::Promote {
            weights,
            class,
            target,
            receiver_ty,
            unbox,
        } => {
            let direct = dispatch::resolved_call(target, receiver_ty, unbox, &value, &call.args);
            let source = &mut body.blocks[block];
            let unwind = source.unwind;
            let tail = source.statements.split_off(position + 1);
            let original = source.statements.pop().unwrap();
            source.statements.push(capture);
            let join = mir::BasicBlock {
                profile: source.profile.clone(),
                name: "dispatch.join".into(),
                statements: tail,
                terminator: std::mem::replace(&mut source.terminator, mir::Terminator::Unreachable),
                terminator_origin: std::mem::take(&mut source.terminator_origin),
                unwind,
            };
            let join = body.blocks.alloc(join);
            let arm = |name: &str, statement| mir::BasicBlock {
                profile: None,
                name: name.into(),
                statements: vec![statement],
                terminator: mir::Terminator::Goto(join),
                terminator_origin: origin.clone(),
                unwind,
            };
            let fast = match destination {
                Some(destination) => mir::CallEffect::Value {
                    destination,
                    call: direct,
                },
                None => mir::CallEffect::Unit(direct),
            };
            let then_block = body
                .blocks
                .alloc(arm("dispatch.hit", stmt(mir::StatementKind::Call(fast))));
            let else_block = body.blocks.alloc(arm("dispatch.miss", original));
            body.blocks[block].terminator = mir::Terminator::Branch {
                profile: None,
                weights: Some(weights),
                cond: observe(
                    mir::ReceiverClassOperation::Equals(class),
                    mir::Type::Boolean,
                ),
                then_block,
                else_block,
            };
            body.blocks[block].terminator_origin = origin;
            inliner.inherit_block_ancestry(function, block, 3);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combines_runs_and_requires_a_cheap_target_for_mixed_sites() {
        let result = predictions(&[
            (1, 9, 11),
            (1, 9, 25),
            (1, 7, 4),
            (2, 9, 31),
            (3, 9, 100),
            (3, 7, 100),
            (3, 1, 32),
        ]);
        assert_eq!(result[&1].len(), 1);
        assert!(result[&1][0].dominant());
        assert_eq!(result[&1][0].weights(), [36, 4]);
        assert!(!result.contains_key(&2));
        assert_eq!(
            result[&3].iter().map(|p| p.receiver).collect::<Vec<_>>(),
            [7, 9]
        );
        assert!(result[&3].iter().all(|p| !p.dominant()));
    }

    #[test]
    fn scales_wide_counts_together_and_keeps_unseen_fallbacks() {
        let max = u64::MAX;
        let result = predictions(&[
            (1, 1, max),
            (1, 1, max),
            (1, 2, max / 8),
            (2, 1, 32),
            (3, 1, max),
            (3, 2, max),
            (3, 3, max),
            (3, 4, max),
        ]);
        let [hit, miss] = result[&3][0].weights();
        assert_eq!(miss, u32::MAX);
        assert!(hit.abs_diff(miss / 3) <= 1);
        let [hit, miss] = result[&1][0].weights();
        assert!(hit > u32::MAX / 2 && hit.abs_diff(miss.saturating_mul(16)) < 32);
        assert_eq!(result[&2][0].weights(), [32, 1]);
    }
}
