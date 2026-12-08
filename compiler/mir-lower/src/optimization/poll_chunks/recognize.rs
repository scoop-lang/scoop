use std::collections::BTreeSet;

use super::{
    Loop,
    checks::facts::{State, Value},
    header, mir, operations, region,
    values::{defined_local, definition, integer},
};

pub(super) fn eligible(
    module: &mir::Module,
    function: &mir::Function,
    head: &header::Header,
    counted: &Loop,
    chunk: u32,
    scope: operations::Scope,
) -> bool {
    !short(head, counted, chunk) && supported(module, function, counted, scope)
}

pub(super) fn supported(
    module: &mir::Module,
    function: &mir::Function,
    counted: &Loop,
    scope: operations::Scope,
) -> bool {
    counted
        .body
        .blocks
        .iter()
        .all(|id| operations::supported(module, &function.body.blocks[*id], scope))
}

pub(super) fn short(head: &header::Header, counted: &Loop, chunk: u32) -> bool {
    head.start
        .zip(integer(head.invariants.resolve(&counted.bound)))
        .is_some_and(|(start, end)| {
            let distance = if head.ascending {
                end - start
            } else {
                start - end
            };
            if distance <= 0 {
                return true;
            }
            let trips = 1 + (distance - 1) / counted.step.abs();
            let signed_limit = 1i128 << (head.kind.width().bits() - 1);
            let last_update = start + trips * counted.step;
            trips <= i128::from(chunk) && (-signed_limit..signed_limit).contains(&last_update)
        })
}

/// Establish induction independently of whether the body may contain calls.
pub(super) fn shape(
    function: &mir::Function,
    header: mir::BlockId,
    head: &header::Header,
    incoming: &[Vec<mir::BlockId>],
) -> Option<Loop> {
    let body = &function.body;
    let region = region::iteration(body, header, head, incoming)?;
    let members = region.blocks.iter().copied().collect::<BTreeSet<_>>();
    let mut temporaries = region
        .blocks
        .iter()
        .flat_map(|id| &body.blocks[*id].statements)
        .filter_map(defined_local)
        .collect::<BTreeSet<_>>();
    for param in &function.params {
        temporaries.remove(&param.local);
        if head.locals.contains(&param.local) {
            return None;
        }
    }
    let mut update = None;
    for (id, candidate) in body.blocks.iter() {
        for (position, statement) in candidate.statements.iter().enumerate() {
            if let Some(local) = defined_local(statement) {
                if !members.contains(&id) {
                    temporaries.remove(&local);
                } else if local == head.index && update.replace((id, position)).is_some() {
                    return None;
                }
                if !head.chain.contains(&id) && head.locals.contains(&local) {
                    return None;
                }
            }
        }
    }
    let mut valid = true;
    let mut live_out = BTreeSet::new();
    let mut index_snapshots = BTreeSet::new();
    for (id, candidate) in body.blocks.iter() {
        mir::visit_block_exprs(candidate, &mut |expr| {
            if let mir::ExprKind::Local(local) = expr.kind
                && !members.contains(&id)
                && temporaries.contains(&local)
            {
                live_out.insert(local);
            }
            if let mir::ExprKind::Local(local) = expr.kind
                && !head.chain.contains(&id)
                && head.locals.contains(&local)
            {
                if members.contains(&id) && head.index_copies.contains(&local) {
                    index_snapshots.insert(local);
                } else {
                    valid = false;
                }
            }
            if matches!(expr.kind, mir::ExprKind::AddressOf { local, .. }
                    if local == head.index || head.locals.contains(&local) || temporaries.contains(&local))
            {
                valid = false;
            }
        });
    }
    if !valid {
        return None;
    }
    temporaries.retain(|local| !live_out.contains(local));
    let update = update?;
    if !head.invariants.dominates(update.0, region.latch) {
        return None;
    }
    let mut state = State::before(function, head, false, &region.blocks, update)?;
    let (_, value) = definition(&body.blocks[update.0].statements[update.1])?;
    let Value::SteppedIndex(step) = state.expression(value) else {
        return None;
    };
    if step == 0 || (step > 0) != head.ascending {
        return None;
    }
    let bound = integer(head.invariants.resolve(&head.bound));
    let max = (1i128 << (head.kind.width().bits() - 1)) - 1;
    let nonnegative = if head.ascending {
        head.start_nonnegative && (step == 1 || bound.is_some_and(|n| n <= max - (step - 1)))
    } else {
        bound.is_some_and(|n| n >= -1) || head.invariants.length(&head.bound).is_some()
    };
    Some(Loop {
        header,
        body: region,
        index: head.index,
        bound: head.bound.clone(),
        kind: head.kind,
        step,
        nonnegative,
        header_chain: head.chain.clone(),
        temporaries,
        index_snapshots,
    })
}
