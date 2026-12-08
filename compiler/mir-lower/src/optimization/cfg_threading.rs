//! Redirect normal edges across empty goto blocks without moving evaluation.

use super::{graph::index, mir};

pub(super) fn run(body: &mut mir::Body) {
    let mut next = vec![None; body.blocks.len()];
    for (id, block) in body.blocks.iter() {
        if block.profile.is_none()
            && block.statements.is_empty()
            && block.unwind.is_none()
            && let mir::Terminator::Goto(target) = block.terminator
        {
            next[index(id)] = Some(target);
        }
    }
    next[index(body.entry)] = None;
    for target in &body.loop_header_polls {
        next[index(target.header())] = None;
    }
    for (_, block) in body.blocks.iter() {
        if let Some(landing) = block.unwind {
            next[index(landing)] = None;
        }
    }
    if next.iter().all(Option::is_none) {
        return;
    }
    let mut resolved = vec![None; next.len()];
    let mut visiting = vec![false; next.len()];
    let mut path = Vec::new();
    for (start, _) in body.blocks.iter() {
        let mut id = start;
        let end = loop {
            if let Some(end) = resolved[index(id)] {
                break Some(end);
            }
            let Some(successor) = next[index(id)] else {
                break Some(id);
            };
            if visiting[index(id)] {
                break None;
            }
            visiting[index(id)] = true;
            path.push(id);
            id = successor;
        };
        for block in path.drain(..) {
            visiting[index(block)] = false;
            // Keep cycles and their original back edges intact.
            resolved[index(block)] = Some(end.unwrap_or(block));
        }
    }
    let redirect = |id: &mut mir::BlockId| {
        if let Some(target) = resolved[index(*id)] {
            *id = target;
        }
    };
    for (_, block) in body.blocks.iter_mut() {
        match &mut block.terminator {
            mir::Terminator::Goto(target) => redirect(target),
            mir::Terminator::Branch {
                cond,
                then_block,
                else_block,
                profile,
                ..
            } => {
                redirect(then_block);
                redirect(else_block);
                if profile.is_none()
                    && then_block == else_block
                    && matches!(
                        cond.kind,
                        mir::ExprKind::Local(_) | mir::ExprKind::BoolLiteral(_)
                    )
                {
                    block.terminator = mir::Terminator::Goto(*then_block);
                }
            }
            mir::Terminator::Switch {
                cases, otherwise, ..
            } => {
                for (_, target) in cases {
                    redirect(target);
                }
                redirect(otherwise);
            }
            _ => {}
        }
    }
}
