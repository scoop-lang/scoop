//! Pass a fresh object's fields until the first operation that needs its identity.

use super::{allocation, index, is_local, mir};
use std::collections::HashMap;

#[derive(Default)]
struct Uses {
    first_object: Option<usize>,
    last_use: Option<usize>,
}

impl Uses {
    fn in_block(
        module: &mir::Module,
        block: &mir::BasicBlock,
        class: mir::ClassId,
        object: mir::LocalId,
    ) -> Self {
        let mut uses = Self::default();
        for position in 0..=block.statements.len() {
            let (mut reads, mut projections) = (0, 0);
            let mut inspect = |expr: &mir::Expr| {
                reads += usize::from(is_local(expr, object));
                if let mir::ExprKind::FieldAccess { receiver, index } = &expr.kind
                    && is_local(receiver, object)
                    && allocation::is_class_field(module, class, receiver, *index, &expr.ty)
                {
                    projections += 1;
                }
            };
            if let Some(stmt) = block.statements.get(position) {
                mir::visit_statement_exprs(stmt, &mut inspect);
            } else {
                mir::visit_terminator_exprs(&block.terminator, &mut inspect);
            }
            if reads != 0 {
                uses.last_use = Some(position);
            }
            if reads != projections {
                uses.first_object.get_or_insert(position);
            }
        }
        uses
    }
}

enum End {
    Scalar,
    Share(usize),
    Materialize(usize),
}

pub(super) struct Plan {
    object: mir::LocalId,
    class: mir::ClassId,
    blocks: Vec<(mir::BlockId, End)>,
}

impl Plan {
    pub(super) fn analyze(
        module: &mir::Module,
        body: &mir::Body,
        class: mir::ClassId,
        object: mir::LocalId,
    ) -> Option<Self> {
        let mut uses = Vec::with_capacity(body.blocks.len());
        let mut predecessors = vec![Vec::new(); body.blocks.len()];
        for (id, block) in body.blocks.iter() {
            uses.push(Uses::in_block(module, block, class, object));
            for target in block.terminator.successors().chain(block.unwind) {
                predecessors[index(target)].push(id);
            }
        }
        // Once the object is dead, both representations can share all remaining work.
        let mut live = vec![false; uses.len()];
        let mut pending: Vec<_> = body
            .blocks
            .iter()
            .filter(|(id, _)| uses[index(*id)].last_use.is_some())
            .map(|(id, _)| id)
            .collect();
        while let Some(id) = pending.pop() {
            if !std::mem::replace(&mut live[index(id)], true) {
                pending.extend(&predecessors[index(id)]);
            }
        }
        let mut seen = vec![false; uses.len()];
        let (mut returns, mut materializes) = (false, false);
        let mut blocks = Vec::new();
        pending.push(body.entry);
        while let Some(id) = pending.pop() {
            if std::mem::replace(&mut seen[index(id)], true) {
                continue;
            }
            let block = &body.blocks[id];
            let used = &uses[index(id)];
            if live[index(id)] {
                // Enter the original EH region in its ordinary heap representation.
                let point = if block.unwind.is_some() {
                    Some(0)
                } else {
                    used.first_object
                };
                if let Some(first) = point {
                    materializes = true;
                    blocks.push((id, End::Materialize(first)));
                    continue;
                }
                let end = match used.last_use {
                    Some(last)
                        if last < block.statements.len()
                            && !block.terminator.successors().any(|to| live[index(to)]) =>
                    {
                        End::Share(last + 1)
                    }
                    _ => End::Scalar,
                };
                blocks.push((id, end));
            }
            returns |= matches!(block.terminator, mir::Terminator::Return { .. });
            pending.extend(block.terminator.normal_successors());
        }
        (returns && materializes).then_some(Self {
            object,
            class,
            blocks,
        })
    }

    pub(super) fn apply(
        &self,
        body: &mut mir::Body,
        arguments: &HashMap<(mir::LocalId, u32), mir::LocalId>,
        fields: &[(u32, mir::Field)],
    ) {
        let mut scalar = vec![None; body.blocks.len()];
        for (id, end) in &self.blocks {
            let source = &mut body.blocks[*id];
            let statements = std::mem::take(&mut source.statements);
            let mut block = source.clone();
            let len = match *end {
                End::Scalar => statements.len(),
                End::Share(at) | End::Materialize(at) => at,
            };
            block.statements.extend_from_slice(&statements[..len]);
            source.statements = statements;
            block.name = format!("{}.fields", block.name);
            scalar[index(*id)] = Some(body.blocks.alloc(block));
        }
        let fast = |id: mir::BlockId| scalar[index(id)].unwrap_or(id);
        body.entry = fast(body.entry);
        body.locals[self.object].mutable = true;
        let polls: Vec<_> = body
            .loop_header_polls
            .iter()
            .filter_map(|p| scalar[index(p.header())].map(mir::LoopHeaderPollTarget::new))
            .collect();
        body.loop_header_polls.extend(polls);
        for (id, end) in &self.blocks {
            let clone = fast(*id);
            match *end {
                End::Scalar => match &mut body.blocks[clone].terminator {
                    mir::Terminator::Goto(target) => *target = fast(*target),
                    mir::Terminator::Branch {
                        then_block,
                        else_block,
                        ..
                    } => {
                        *then_block = fast(*then_block);
                        *else_block = fast(*else_block);
                    }
                    mir::Terminator::Switch {
                        cases, otherwise, ..
                    } => {
                        for (_, target) in cases {
                            *target = fast(*target);
                        }
                        *otherwise = fast(*otherwise);
                    }
                    _ => {}
                },
                End::Share(at) | End::Materialize(at) => {
                    let continuation = if at == 0 {
                        body.blocks[clone].profile = None;
                        *id
                    } else {
                        let source = &mut body.blocks[*id];
                        let mut statements = std::mem::take(&mut source.statements);
                        let mut suffix = source.clone();
                        suffix.profile = None;
                        suffix.name = format!("{}.shared", suffix.name);
                        suffix.statements = statements.split_off(at);
                        source.statements = statements;
                        let next = body.blocks.alloc(suffix);
                        body.blocks[*id].terminator = mir::Terminator::Goto(next);
                        next
                    };
                    let block = &mut body.blocks[clone];
                    block.unwind = None;
                    block.terminator = mir::Terminator::Goto(continuation);
                }
            }
            let block = &mut body.blocks[clone];
            mir::visit_block_exprs_mut(block, &mut |expr| {
                super::materialize::replace_field(expr, arguments)
            });
            if matches!(end, End::Materialize(_)) {
                let source = &body.blocks[*id];
                let origin = source.terminator_origin.clone();
                let span =
                    source.statements.last().map(|s| s.span).unwrap_or_else(|| {
                        mir::SourceSpan::new(0, 0).expect("empty synthetic span")
                    });
                let block = &mut body.blocks[clone];
                let object = mir::Expr::local(self.object, mir::Type::Class(self.class));
                let mut emit = |kind| {
                    block.statements.push(mir::Statement {
                        kind,
                        span,
                        debug_origin: origin.clone(),
                    })
                };
                emit(mir::StatementKind::Assign {
                    local: self.object,
                    value: mir::Expr::new(
                        object.ty.clone(),
                        mir::ExprKind::ClassAlloc {
                            class_id: self.class,
                        },
                    ),
                });
                for (field, ty) in fields {
                    emit(mir::StatementKind::FieldSet {
                        object: object.clone(),
                        index: *field,
                        value: mir::Expr::local(arguments[&(self.object, *field)], ty.ty.clone()),
                    });
                }
            }
        }
    }
}
