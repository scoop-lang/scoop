//! Batch visits within a completed, straight-line scalar chunk. Every marker
//! keeps its logical counter and inline path, including in the scalar tail.
use std::num::NonZeroU32;

use super::{Loop, mir, region::Region};
use crate::optimization::profile_counts::completes;

pub(super) fn has_marker(block: &mir::BasicBlock) -> bool {
    block
        .statements
        .iter()
        .any(|s| matches!(s.kind, mir::StatementKind::ProfileCounter(_)))
}

pub(super) fn scalar(block: &mir::BasicBlock) -> bool {
    if block.unwind.is_some()
        || !block.statements.iter().all(|s| match &s.kind {
            mir::StatementKind::ProfileCounter(_) => true,
            mir::StatementKind::ValDecl { init: expr, .. }
            | mir::StatementKind::Assign { value: expr, .. }
            | mir::StatementKind::Expr(expr) => completes(expr),
            _ => false,
        })
    {
        return false;
    }
    let mut scalar = true;
    mir::visit_block_exprs(block, &mut |expr| {
        scalar &= matches!(
            expr.ty,
            mir::Type::Integer(_) | mir::Type::Boolean | mir::Type::Unit
        );
    });
    scalar
}

pub(super) fn eligible(function: &mir::Function, counted: &Loop) -> bool {
    let blocks = &function.body.blocks;
    counted.header_chain.iter().all(|id| scalar(&blocks[*id]))
        && counted.body.blocks.iter().all(|id| {
            let block = &blocks[*id];
            matches!(block.terminator, mir::Terminator::Goto(_)) && scalar(block)
        })
}

pub(super) fn completion(
    body: &mut mir::Body,
    header: mir::BlockId,
    full: &Region,
    chunk: u32,
) -> mir::BlockId {
    let mut updates = Vec::new();
    let mut add = |marker: &mir::ProfileMarker, step: u32| {
        let mut marker = marker.clone();
        marker.step = NonZeroU32::new(step).expect("a full chunk skips at least one header");
        updates.push(marker.statement());
    };
    for statement in &body.blocks[header].statements {
        if let mir::StatementKind::ProfileCounter(marker) = &statement.kind {
            add(marker, chunk - 1);
        }
    }
    for id in &full.blocks {
        body.blocks[*id].statements.retain(|s| {
            if let mir::StatementKind::ProfileCounter(marker) = &s.kind {
                add(marker, chunk);
                false
            } else {
                true
            }
        });
    }
    body.blocks.alloc(mir::BasicBlock {
        name: format!("poll.counted.{}", body.blocks.len()),
        profile: None,
        terminator_origin: Default::default(),
        statements: updates,
        terminator: mir::Terminator::Goto(header),
        unwind: None,
    })
}
