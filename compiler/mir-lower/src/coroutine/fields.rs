//! Keep only the observed stored fields of value snapshots across suspension.

use super::*;
use crate::cfg::{CallSite, CallSiteKind, SuspendCall};
use mir::cfg::index;
use std::collections::{BTreeMap, BTreeSet};

mod uses;

#[derive(Default)]
pub(super) struct EntryFields {
    replaced: BTreeSet<mir::LocalId>,
    pub fields: BTreeMap<mir::LocalId, (mir::LocalId, u32)>,
    pub clear_after_load: Vec<mir::LocalId>,
}

impl EntryFields {
    pub fn initial_locals(&self, params: &[mir::Param]) -> Vec<mir::LocalId> {
        params
            .iter()
            .map(|p| p.local)
            .filter(|id| !self.replaced.contains(id))
            .chain(self.fields.keys().copied())
            .collect()
    }
}

pub(super) fn project_field(
    source: mir::LocalId,
    ty: &mir::Type,
    field: u32,
    result: &mir::Type,
) -> mir::Expr {
    mir::Expr::new(
        result.clone(),
        mir::ExprKind::FieldAccess {
            receiver: Box::new(mir::Expr::local(source, ty.clone())),
            index: field,
        },
    )
}

fn field(expr: &mir::Expr) -> Option<(mir::LocalId, u32)> {
    if let mir::ExprKind::FieldAccess { receiver, index } = &expr.kind
        && let mir::ExprKind::Local(id) = receiver.kind
    {
        Some((id, *index))
    } else {
        None
    }
}

pub(super) fn project(
    lowerer: &mut Lowerer,
    coroutine: mir::CoroutineFunctionId,
    sites: &[SuspendSite],
    calls: &mut [CallSite],
) -> Option<EntryFields> {
    let metadata = &lowerer.coroutines.functions[coroutine];
    let function_id = metadata.function;
    let function = &mut lowerer.functions[function_id];
    let selected = uses::select(function, &lowerer.structs.defs, sites, calls);
    if selected.is_empty() {
        return None;
    }
    let mut entry = EntryFields::default();
    let mut mirrors = BTreeMap::<mir::LocalId, BTreeMap<u32, mir::LocalId>>::new();
    let locals = &mut function.body.locals;
    let mut initial = Vec::new();
    let results: HashSet<_> = sites.iter().filter_map(|s| s.resume.destination).collect();
    for (source, usage) in selected {
        let param = function.params.iter().any(|p| p.local == source);
        if param && !usage.whole_before {
            entry.replaced.insert(source);
        }
        if (param && usage.whole_before || results.contains(&source))
            && !crate::types::mir_type_gc_free(
                &locals[source].ty,
                &lowerer.structs.defs,
                &lowerer.enums.defs,
            )
        {
            entry.clear_after_load.push(source);
        }
        for (field, ty) in usage.fields {
            let id = locals.alloc(mir::Local {
                name: format!("{}.field.{field}", locals[source].name),
                ty: ty.clone(),
                debug_variable: Default::default(),
                mutable: true,
            });
            lowerer.local_values.record_generated_local(
                function_id,
                id,
                metadata.source,
                hir::StructuralDefinitionSiteRole::CoroutineTransform,
                hir::SyntheticLocalRole::Temporary,
            );
            mirrors.entry(source).or_default().insert(field, id);
            if param {
                if usage.whole_before {
                    initial.push(statement(mir::StatementKind::Assign {
                        local: id,
                        value: project_field(source, &locals[source].ty, field, &ty),
                    }));
                } else {
                    entry.fields.insert(id, (source, field));
                }
            }
        }
    }
    let mut rewrite = |expr: &mut mir::Expr| {
        if let Some((source, field)) = field(expr)
            && let Some(slot) = mirrors.get(&source).and_then(|slots| slots.get(&field))
        {
            expr.kind = mir::ExprKind::Local(*slot);
        }
    };
    let mut positions = Vec::new();
    for (_, block) in function.body.blocks.iter_mut() {
        let mut offsets = Vec::with_capacity(block.statements.len() + 1);
        for mut stmt in std::mem::take(&mut block.statements) {
            offsets.push(block.statements.len());
            let destination = mir::cfg::defined_local(&stmt);
            mir::visit_statement_exprs_mut(&mut stmt, &mut rewrite);
            block.statements.push(stmt);
            if let Some(source) = destination
                && let Some(fields) = mirrors.get(&source)
            {
                for (&field, &slot) in fields {
                    block.statements.push(statement(mir::StatementKind::Assign {
                        local: slot,
                        value: project_field(source, &locals[source].ty, field, &locals[slot].ty),
                    }));
                }
            }
        }
        offsets.push(block.statements.len());
        positions.push(offsets);
        mir::visit_terminator_exprs_mut(&mut block.terminator, &mut rewrite);
    }
    for call in calls {
        call.statement = positions[index(call.block)][call.statement];
    }
    if !initial.is_empty() {
        function.body.entry = function.body.blocks.alloc(mir::BasicBlock {
            profile: None,
            name: "coroutine.entry.fields".into(),
            statements: initial,
            terminator: mir::Terminator::Goto(function.body.entry),
            unwind: None,
            terminator_origin: Default::default(),
        });
    }
    Some(entry)
}
