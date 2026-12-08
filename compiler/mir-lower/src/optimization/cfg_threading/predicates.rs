//! Thread an incoming edge through a pure test when its actual value is known.

use super::{index, mir};
use std::collections::VecDeque;

#[derive(Clone, Copy, Eq, PartialEq)]
struct Fact {
    local: mir::LocalId,
    bits: u64,
}

fn boolean(expr: &mir::Expr) -> Option<(mir::LocalId, bool)> {
    match &expr.kind {
        mir::ExprKind::Local(local) => Some((*local, true)),
        mir::ExprKind::Unary {
            op: mir::UnOp::BoolNot,
            operand,
        } => boolean(operand).map(|(local, positive)| (local, !positive)),
        _ => None,
    }
}

fn outgoing(block: &mir::BasicBlock, fact: Option<Fact>) -> Option<Fact> {
    fact.filter(|known| {
        !block
            .statements
            .iter()
            .any(|s| mir::cfg::defined_local(s) == Some(known.local))
    })
}

// Edge indices follow Terminator::normal_successors (switch cases, then default).
fn on_edge(
    term: &mir::Terminator,
    edge: usize,
    incoming: Option<Fact>,
    addressed: &[bool],
) -> Option<Fact> {
    let exact = match term {
        mir::Terminator::Branch { cond, .. } => boolean(cond).map(|(local, positive)| Fact {
            local,
            bits: u64::from((edge == 0) == positive),
        }),
        mir::Terminator::Switch { value, cases, .. } => match value.kind {
            mir::ExprKind::Local(local) => {
                cases.get(edge).map(|(bits, _)| Fact { local, bits: *bits })
            }
            _ => None,
        },
        _ => None,
    };
    exact
        .filter(|fact| !addressed[index(fact.local)])
        .or(incoming)
}

fn destination(term: &mir::Terminator, fact: Fact) -> Option<mir::BlockId> {
    match term {
        mir::Terminator::Branch {
            cond,
            then_block,
            else_block,
            ..
        } => {
            let (local, positive) = boolean(cond)?;
            (local == fact.local).then_some(if (fact.bits != 0) == positive {
                *then_block
            } else {
                *else_block
            })
        }
        mir::Terminator::Switch {
            value,
            cases,
            otherwise,
            ..
        } if matches!(value.kind, mir::ExprKind::Local(local) if local == fact.local) => Some(
            cases
                .iter()
                .find(|(bits, _)| *bits == fact.bits)
                .map_or(*otherwise, |case| case.1),
        ),
        _ => None,
    }
}

pub(super) fn run(body: &mut mir::Body, protected: &[bool]) {
    let candidates: Vec<_> = body
        .blocks
        .iter()
        .map(|(id, block)| {
            !protected[index(id)]
                && block.statements.is_empty()
                && block.unwind.is_none()
                && match &block.terminator {
                    mir::Terminator::Branch { cond, .. } => boolean(cond).is_some(),
                    mir::Terminator::Switch { value, .. } => {
                        matches!(value.kind, mir::ExprKind::Local(_))
                    }
                    _ => false,
                }
        })
        .collect();
    if !candidates.iter().any(|&candidate| candidate) {
        return;
    }

    let mut addressed = vec![false; body.locals.len()];
    for (_, block) in body.blocks.iter() {
        mir::visit_block_exprs(block, &mut |expr| {
            if let mir::ExprKind::AddressOf { local, .. } = expr.kind {
                addressed[index(local)] = true;
            }
        });
    }
    // An unreached block is distinct from a reached block with no common fact.
    let mut entries = vec![None; body.blocks.len()];
    entries[index(body.entry)] = Some(None);
    let mut pending = VecDeque::from([body.entry]);
    while let Some(id) = pending.pop_front() {
        let block = &body.blocks[id];
        let active = outgoing(block, entries[index(id)].flatten());
        let mut propagate = |target, fact| {
            let slot = &mut entries[index(target)];
            match slot {
                Some(previous) if previous.is_none() || *previous == fact => return,
                Some(_) => *slot = Some(None),
                None => *slot = Some(fact),
            }
            pending.push_back(target);
        };
        if let Some(landing) = block.unwind {
            propagate(landing, None);
        }
        for (edge, target) in block.terminator.normal_successors().enumerate() {
            propagate(target, on_edge(&block.terminator, edge, active, &addressed));
        }
    }

    let mut redirects = Vec::new();
    for (id, block) in body.blocks.iter() {
        let Some(entry) = entries[index(id)] else {
            continue;
        };
        let active = outgoing(block, entry);
        for (edge, target) in block.terminator.normal_successors().enumerate() {
            if candidates[index(target)]
                && let Some(fact) = on_edge(&block.terminator, edge, active, &addressed)
                && let Some(next) = destination(&body.blocks[target].terminator, fact)
                && next != target
            {
                redirects.push((id, edge, next));
            }
        }
    }
    for (id, edge, next) in redirects {
        let target = match &mut body.blocks[id].terminator {
            mir::Terminator::Goto(target) => target,
            mir::Terminator::Branch {
                then_block,
                else_block,
                ..
            } => {
                if edge == 0 {
                    then_block
                } else {
                    else_block
                }
            }
            mir::Terminator::Switch {
                cases, otherwise, ..
            } => cases.get_mut(edge).map_or(otherwise, |case| &mut case.1),
            _ => unreachable!("only normal edges can be redirected"),
        };
        *target = next;
    }
}
