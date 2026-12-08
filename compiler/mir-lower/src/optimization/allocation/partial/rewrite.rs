//! Split the escaping edge while preserving computations and post-publication loads.

use super::super::{origins::Projection, storage};
use super::{Candidate, Plan, exit::field, mir};
use crate::local_values::LocalValueRegistry;
use scoop_identity::CallableMaterialization;

pub(super) fn apply(
    function: &mut mir::Function,
    id: mir::FunctionId,
    owner: CallableMaterialization,
    registry: &mut LocalValueRegistry,
    candidate: Candidate,
    class: &mir::DeclaredClass,
    plan: Plan,
) {
    let slots: Vec<_> = class
        .fields
        .iter()
        .enumerate()
        .map(|(i, f)| {
            storage::local(
                function,
                id,
                owner,
                registry,
                candidate.object,
                Projection::Field(i as u32),
                &f.ty,
            )
        })
        .collect();
    let body = &mut function.body;
    let mut stores = vec![None; slots.len()];
    for (site, which) in plan.writes {
        let i = which as usize;
        let source = &mut body.blocks[site.block].statements[site.statement];
        let mut store = source.clone();
        let mir::StatementKind::FieldSet { value, .. } = &mut store.kind else {
            unreachable!()
        };
        let rhs = std::mem::replace(
            value,
            mir::Expr::local(slots[i], class.fields[i].ty.clone()),
        );
        source.kind = mir::StatementKind::Assign {
            local: slots[i],
            value: rhs,
        };
        stores[i] = Some(store);
    }
    let allocation = body.blocks[candidate.site.block]
        .statements
        .remove(candidate.site.statement);
    let mut fast = body.blocks[plan.exit].clone();
    fast.name = format!("scalar.exit.{}", body.blocks.len());
    let mut replace = |e: &mut mir::Expr| {
        if let Some(i) = field(e, candidate.object) {
            *e = mir::Expr::local(slots[i as usize], e.ty.clone())
                .with_debug_origin(e.debug_origin.clone());
        }
    };
    for statement in &mut fast.statements {
        mir::visit_statement_exprs_mut(statement, &mut replace);
    }
    mir::visit_terminator_exprs_mut(&mut fast.terminator, &mut replace);
    let fast = body.blocks.alloc(fast);
    let escape = body.blocks.alloc(mir::BasicBlock {
        profile: None,
        terminator_origin: body.blocks[plan.branch].terminator_origin.clone(),
        name: format!("materialize.{}", body.blocks.len()),
        statements: std::iter::once(allocation)
            .chain(stores.into_iter().flatten())
            .collect(),
        terminator: mir::Terminator::Goto(plan.escape),
        unwind: None,
    });
    let mir::Terminator::Branch {
        then_block,
        else_block,
        ..
    } = &mut body.blocks[plan.branch].terminator
    else {
        unreachable!()
    };
    (*then_block, *else_block) = if plan.fast_on_true {
        (fast, escape)
    } else {
        (escape, fast)
    };
}
