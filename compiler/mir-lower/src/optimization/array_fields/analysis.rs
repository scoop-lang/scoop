//! Local allocation uses and the interval between reading and updating a slot.

use super::{Subscript, index, local, mir};
use crate::optimization::graph;
use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Position {
    pub block: mir::BlockId,
    pub offset: usize,
}

#[derive(Default)]
struct Local {
    writes: usize,
    definition: Option<Position>,
    addressed: bool,
    private: bool,
    reads: usize,
    array_uses: usize,
}

pub(super) struct Analysis<'a> {
    body: &'a mir::Body,
    locals: Vec<Local>,
    predecessors: Vec<Vec<mir::BlockId>>,
    unwind_entry: Vec<bool>,
}

fn writes(kind: &mir::StatementKind) -> Option<mir::LocalId> {
    match kind {
        mir::StatementKind::ValDecl { local, .. } | mir::StatementKind::Assign { local, .. } => {
            Some(*local)
        }
        mir::StatementKind::Call(mir::CallEffect::Value { destination, .. }) => Some(*destination),
        _ => None,
    }
}

fn assigned(kind: &mir::StatementKind) -> Option<&mir::Expr> {
    match kind {
        mir::StatementKind::ValDecl { init, .. }
        | mir::StatementKind::Assign { value: init, .. } => Some(init),
        _ => None,
    }
}

impl<'a> Analysis<'a> {
    pub(super) fn new(function: &'a mir::Function) -> Self {
        let body = &function.body;
        let mut locals = (0..body.locals.len())
            .map(|_| Local::default())
            .collect::<Vec<_>>();
        let mut predecessors = vec![Vec::new(); body.blocks.len()];
        let mut unwind_entry = vec![false; body.blocks.len()];
        for param in &function.params {
            locals[index(param.local)].writes += 1;
        }
        for (id, block) in body.blocks.iter() {
            for target in graph::terminator_edges(&block.terminator) {
                predecessors[target].push(id);
            }
            if let Some(target) = block.unwind {
                unwind_entry[index(target)] = true;
            }
            for (offset, statement) in block.statements.iter().enumerate() {
                if let Some(dest) = writes(&statement.kind) {
                    let entry = &mut locals[index(dest)];
                    entry.writes += 1;
                    entry.definition = Some(Position { block: id, offset });
                    entry.private = assigned(&statement.kind).is_some_and(|expr| {
                        matches!(
                            expr.kind,
                            mir::ExprKind::ArrayAllocate { .. }
                                | mir::ExprKind::ArrayLiteral { .. }
                                | mir::ExprKind::ArrayClone { .. }
                                | mir::ExprKind::ArrayAssembly { .. }
                        )
                    });
                }
                if let mir::StatementKind::ArraySet { array, .. } = &statement.kind
                    && let Some(id) = local(array)
                {
                    locals[index(id)].array_uses += 1;
                }
            }
            mir::visit_block_exprs(block, &mut |expr| match &expr.kind {
                mir::ExprKind::Local(id) => locals[index(*id)].reads += 1,
                mir::ExprKind::AddressOf { local, .. } => locals[index(*local)].addressed = true,
                mir::ExprKind::ArrayGet { array, .. }
                | mir::ExprKind::ArrayLen { operand: array, .. } => {
                    if let Some(id) = local(array) {
                        locals[index(id)].array_uses += 1;
                    }
                }
                _ => {}
            });
        }
        // An alias still present after copy propagation, a capture, a call argument or
        // a returned array makes at least one use escape this set of direct accesses.
        for entry in &mut locals {
            entry.private &=
                entry.writes == 1 && !entry.addressed && entry.reads == entry.array_uses;
        }
        Self {
            body,
            locals,
            predecessors,
            unwind_entry,
        }
    }

    pub(super) fn statement(&self, p: Position) -> &'a mir::Statement {
        &self.body.blocks[p.block].statements[p.offset]
    }

    pub(super) fn definition(&self, id: mir::LocalId) -> Option<(Position, &'a mir::Expr)> {
        let entry = &self.locals[index(id)];
        if entry.writes != 1 || entry.addressed {
            return None;
        }
        let p = entry.definition?;
        Some((p, assigned(&self.statement(p).kind)?))
    }

    pub(super) fn has_private_array(&self) -> bool {
        self.locals.iter().any(|entry| entry.private)
    }

    pub(super) fn is_private(&self, array: mir::LocalId) -> bool {
        self.locals[index(array)].private
    }

    pub(super) fn valid_index(&self, subscript: Subscript) -> bool {
        !matches!(subscript, Subscript::Local(id) if self.locals[index(id)].addressed)
    }

    /// Every path back from end must reach start before entry, an exceptional
    /// predecessor, another write to this array, or a new array/index value.
    pub(super) fn undisturbed(
        &self,
        start: Position,
        end: Position,
        array: mir::LocalId,
        subscript: Subscript,
    ) -> bool {
        let mut pending = vec![end];
        let mut seen = HashSet::new();
        let mut reached = false;
        while let Some(p) = pending.pop() {
            if !seen.insert(p) {
                continue;
            }
            let statements = &self.body.blocks[p.block].statements;
            let at_start = p.block == start.block && start.offset < p.offset;
            let from = if at_start { start.offset + 1 } else { 0 };
            for statement in &statements[from..p.offset] {
                if writes(&statement.kind)
                    .is_some_and(|w| w == array || subscript == Subscript::Local(w))
                    || matches!(&statement.kind, mir::StatementKind::ArraySet { array: receiver, .. }
                        if local(receiver) == Some(array))
                {
                    return false;
                }
            }
            if at_start {
                reached = true;
                continue;
            }
            if p.block == self.body.entry || self.unwind_entry[index(p.block)] {
                return false;
            }
            for &block in &self.predecessors[index(p.block)] {
                pending.push(Position {
                    block,
                    offset: self.body.blocks[block].statements.len(),
                });
            }
        }
        reached
    }
}
