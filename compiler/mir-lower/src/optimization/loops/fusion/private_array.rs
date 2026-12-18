use super::super::{
    header::Header,
    mir,
    values::{self, Length},
};
use crate::optimization::graph::index;

/// Verify that both traversals use precisely the length of this allocation,
/// and that its reference has no observable aliases before either can finish.
pub(super) fn covers(
    function: &mir::Function,
    incoming: &[Vec<mir::BlockId>],
    second: mir::BlockId,
    array: Length,
    first_head: &Header,
    second_head: &Header,
) -> bool {
    let body = &function.body;
    let Some((created, count)) = body.blocks.iter().find_map(|(id, block)| {
        block
            .statements
            .iter()
            .filter_map(values::definition)
            .find_map(|(local, expr)| {
                if local == array.array
                    && let mir::ExprKind::ArrayAllocate { array_type, count } = &expr.kind
                    && *array_type == array.array_type
                {
                    Some((id, count.as_ref()))
                } else {
                    None
                }
            })
    }) else {
        return false;
    };
    let full_length = |head: &Header| {
        let invariants = &head.invariants;
        if !invariants.contains(array.array) || !invariants.dominates(created, head.preheader) {
            return false;
        }
        if invariants.length(&head.bound) == Some(array) {
            return true;
        }
        let bound = invariants.resolve(&head.bound);
        let count = invariants.resolve(count);
        match (&bound.kind, &count.kind) {
            (mir::ExprKind::Local(a), mir::ExprKind::Local(b)) => a == b && invariants.contains(*a),
            (mir::ExprKind::IntegerLiteral(a), mir::ExprKind::IntegerLiteral(b)) => a == b,
            _ => false,
        }
    };
    if !full_length(first_head) || !full_length(second_head) {
        return false;
    }
    // Walk predecessors up to the allocation. Publishing after the second
    // loop is fine, unless control can return here with that same instance.
    let mut seen = vec![false; body.blocks.len()];
    let mut queue = vec![second];
    while let Some(id) = queue.pop() {
        if std::mem::replace(&mut seen[index(id)], true) {
            continue;
        }
        if !direct_uses(&body.blocks[id], array.array) {
            return false;
        }
        if id != created {
            queue.extend(&incoming[index(id)]);
        }
    }
    true
}

fn direct_uses(block: &mir::BasicBlock, array: mir::LocalId) -> bool {
    let refers = |e: &mir::Expr| matches!(e.kind, mir::ExprKind::Local(local) if local == array);
    let mut reads = 0;
    let mut direct = block
        .statements
        .iter()
        .filter(|s| matches!(&s.kind, mir::StatementKind::ArraySet { array, .. } if refers(array)))
        .count();
    let mut addressed = false;
    mir::visit_block_exprs(block, &mut |expr| match &expr.kind {
        mir::ExprKind::ArrayGet { array, .. } | mir::ExprKind::ArrayLen { operand: array, .. }
            if refers(array) =>
        {
            direct += 1
        }
        mir::ExprKind::AddressOf { local, .. } if *local == array => addressed = true,
        _ if refers(expr) => reads += 1,
        _ => {}
    });
    !addressed && reads == direct
}
