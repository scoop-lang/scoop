//! Forward complete elements between adjacent traversals of a fresh local array.

use std::collections::BTreeSet;

use scoop_identity::{CallableMaterialization, StructuralDefinitionSiteRole, SyntheticLocalRole};

use super::{LocalValueRegistry, checks, header, linear, mir, values};
use crate::optimization::graph::index;

mod iteration;
mod private_array;

use iteration::Iteration;

pub(super) fn run(
    module: &mut mir::Module,
    id: mir::FunctionId,
    owner: CallableMaterialization,
    registry: &mut LocalValueRegistry,
    chunk: u32,
) {
    let body = &module.functions[id].body;
    if body.loop_header_polls.len() < 2
        || !body.blocks.iter().any(|(_, block)| {
            block
                .statements
                .iter()
                .filter_map(values::definition)
                .any(|(_, e)| matches!(e.kind, mir::ExprKind::ArrayAllocate { .. }))
        })
    {
        return;
    }
    while let Some(pair) = find(module, &module.functions[id], chunk) {
        let body = &mut module.functions[id].body;
        let element = body.locals.alloc(mir::Local {
            debug_variable: Default::default(),
            name: format!("$array.element.{}", body.locals.len()),
            ty: pair.first.element.clone(),
            mutable: false,
        });
        registry.record_generated_local(
            id,
            element,
            owner,
            StructuralDefinitionSiteRole::SyntheticValue,
            SyntheticLocalRole::Temporary,
        );
        pair.apply(body, element);
    }
}

struct Pair {
    first: Iteration,
    second: Iteration,
    initializers: Vec<mir::Statement>,
}

fn find(module: &mir::Module, function: &mir::Function, chunk: u32) -> Option<Pair> {
    let body = &function.body;
    let headers: BTreeSet<_> = body.loop_header_polls.iter().map(|p| p.header()).collect();
    let incoming = linear::predecessors(body);
    for poll in body.loop_header_polls.iter().rev() {
        let first = poll.header();
        let mir::Terminator::Branch {
            else_block: between,
            ..
        } = body.blocks[first].terminator
        else {
            continue;
        };
        let mir::Terminator::Goto(second) = body.blocks[between].terminator else {
            continue;
        };
        if first == second || !headers.contains(&second) || incoming[index(between)] != [first] {
            continue;
        }
        if let Some(pair) = analyze(module, function, &incoming, first, second, chunk) {
            return Some(pair);
        }
    }
    None
}

fn analyze(
    module: &mir::Module,
    function: &mir::Function,
    incoming: &[Vec<mir::BlockId>],
    first_id: mir::BlockId,
    second_id: mir::BlockId,
    chunk: u32,
) -> Option<Pair> {
    let body = &function.body;
    let first_head = header::analyze(module, function, first_id, incoming, false)?;
    let second_head = header::analyze(module, function, second_id, incoming, false)?;
    if first_head.exit != second_head.preheader
        || first_head.kind != second_head.kind
        || incoming[index(second_head.exit)] != [second_id]
        || body.blocks[first_head.exit].unwind.is_some()
    {
        return None;
    }
    let first = Iteration::read(module, function, first_id, &first_head, incoming, chunk)?;
    let second = Iteration::read(module, function, second_id, &second_head, incoming, chunk)?;
    if first.store.is_none()
        || !second.loads
        || first.array != second.array
        || first.element != second.element
        || !private_array::covers(
            function,
            incoming,
            second_id,
            first.array,
            &first_head,
            &second_head,
        )
    {
        return None;
    }
    let mut initializers = Vec::new();
    let mut second_writes = second.writes.clone();
    for statement in &body.blocks[first_head.exit].statements {
        let (local, init) = values::definition(statement)?;
        if !matches!(
            init.kind,
            mir::ExprKind::IntegerLiteral(_)
                | mir::ExprKind::BoolLiteral(_)
                | mir::ExprKind::FloatLiteral(_)
        ) {
            return None;
        }
        second_writes.insert(local);
        if local != second.index {
            initializers.push(statement.clone());
        }
    }
    let shared_index = (first.index == second.index).then_some(first.index);
    let independent = |writes: &BTreeSet<_>, other: &BTreeSet<_>| {
        writes
            .intersection(other)
            .all(|local| Some(*local) == shared_index)
    };
    if !independent(&first.writes, &second.reads)
        || !independent(&second_writes, &first.reads)
        || !independent(&first.writes, &second_writes)
    {
        return None;
    }
    // A pointer kept outside these loops can observe writes to a scalar, too.
    let mut exposed = false;
    for (_, block) in body.blocks.iter() {
        mir::visit_block_exprs(block, &mut |e| {
            if let mir::ExprKind::AddressOf { local, .. } = e.kind {
                exposed |= first.reads.contains(&local)
                    || first.writes.contains(&local)
                    || second.reads.contains(&local)
                    || second_writes.contains(&local);
            }
        });
    }
    (!exposed).then_some(Pair {
        first,
        second,
        initializers,
    })
}

impl Pair {
    fn apply(self, body: &mut mir::Body, element: mir::LocalId) {
        let Self {
            mut first,
            mut second,
            initializers,
        } = self;
        let slot = mir::Expr::local(element, first.element.clone());
        let store = first.store.expect("first traversal produces an element");
        let mut write = first.statements.remove(store);
        let mut saved = write.clone();
        let mir::StatementKind::ArraySet { value, .. } = &mut write.kind else {
            unreachable!("producer store identified during analysis")
        };
        saved.kind = mir::StatementKind::ValDecl {
            local: element,
            init: std::mem::replace(value, slot.clone()),
        };
        first.statements.insert(store, saved);
        if second.store.is_none() {
            first.statements.insert(store + 1, write);
        }
        let step = first
            .statements
            .pop()
            .expect("unit increment ends the traversal");
        second.statements.pop();
        for mut statement in second.statements {
            mir::visit_statement_exprs_mut(&mut statement, &mut |e| match e.kind {
                mir::ExprKind::ArrayGet { .. } => e.kind = mir::ExprKind::Local(element),
                mir::ExprKind::Local(local) if local == second.index => {
                    e.kind = mir::ExprKind::Local(first.index)
                }
                _ => {}
            });
            first.statements.push(statement);
        }
        if first.index != second.index {
            let ty = body.locals[first.index].ty.clone();
            let mut finish = step.clone();
            finish.kind = mir::StatementKind::Assign {
                local: second.index,
                value: mir::Expr::local(first.index, ty),
            };
            body.blocks[second.exit].statements.insert(0, finish);
        }
        first.statements.push(step);
        body.blocks[first.preheader].statements.extend(initializers);
        let inner = &mut body.blocks[first.inner];
        inner.statements = first.statements;
        inner.terminator = mir::Terminator::Goto(first.header);
        let mir::Terminator::Branch { else_block, .. } = &mut body.blocks[first.header].terminator
        else {
            unreachable!("counted loop header")
        };
        *else_block = second.exit;
        checks::prune(body);
    }
}
