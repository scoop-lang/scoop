//! Find a scalar continuation whose successors cannot observe this instance.

use super::{Branches, Candidate, index, is_local, mir};

pub(super) fn field(expr: &mir::Expr, object: mir::LocalId) -> Option<u32> {
    if let mir::ExprKind::FieldAccess { receiver, index } = &expr.kind
        && is_local(receiver, object)
    {
        Some(*index)
    } else {
        None
    }
}

pub(super) fn scalar_exit(
    body: &mir::Body,
    cfg: &Branches,
    mut block: mir::BlockId,
    candidate: &Candidate,
) -> Option<mir::BlockId> {
    for _ in 0..body.blocks.len() {
        let node = &body.blocks[block];
        if cfg.polls[index(block)] || node.unwind.is_some() {
            return None;
        }
        // Copy only result projections. Any other statement stays on its original path.
        if !node.statements.iter().all(|s| {
            matches!(&s.kind,
            mir::StatementKind::Assign { value, .. } if field(value, candidate.object).is_some())
        }) {
            return None;
        }
        match &node.terminator {
            mir::Terminator::Goto(next) if node.statements.is_empty() => block = *next,
            mir::Terminator::Goto(next) => {
                return dead_before_next_allocation(body, cfg, *next, candidate).then_some(block);
            }
            mir::Terminator::Return { value } => {
                // Each direct projection contains exactly one use of this object.
                let (mut uses, mut projections) = (0, 0);
                mir::visit_expr(value, &mut |e| {
                    uses += usize::from(is_local(e, candidate.object));
                    projections += usize::from(field(e, candidate.object).is_some());
                });
                return (uses == projections).then_some(block);
            }
            _ => return None,
        }
    }
    None
}

fn dead_before_next_allocation(
    body: &mir::Body,
    cfg: &Branches,
    start: mir::BlockId,
    candidate: &Candidate,
) -> bool {
    let mut visited = vec![false; body.blocks.len()];
    let mut pending = vec![index(start)];
    while let Some(id) = pending.pop() {
        if std::mem::replace(&mut visited[id], true) {
            continue;
        }
        let block = &body.blocks[mir::BlockId::from_raw(la_arena::RawIdx::from_u32(id as u32))];
        let redefines = id == index(candidate.site.block);
        let end = if redefines {
            candidate.site.statement
        } else {
            block.statements.len()
        };
        let mut needed = false;
        for statement in &block.statements[..end] {
            mir::visit_statement_exprs(statement, &mut |e| needed |= is_local(e, candidate.object));
        }
        if !redefines {
            mir::visit_terminator_exprs(&block.terminator, &mut |e| {
                needed |= is_local(e, candidate.object)
            });
            pending.extend(cfg.edges[id].iter().copied());
        }
        if needed {
            return false;
        }
    }
    true
}
