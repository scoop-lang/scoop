//! Scalar replacement of ordinary value locals, including loop-carried copies.

mod address;
mod uses;

use scoop_identity::{CallableMaterialization, StructuralDefinitionSiteRole, SyntheticLocalRole};

use super::{graph::index, inline, mir};
use crate::local_values::LocalValueRegistry;

struct Fields {
    ty: mir::Type,
    slots: Vec<Option<mir::LocalId>>,
}

fn constructor(value: &mir::Expr) -> Option<&[mir::Expr]> {
    match &value.kind {
        mir::ExprKind::TupleLiteral(fields)
        | mir::ExprKind::StructInit { args: fields, .. }
        | mir::ExprKind::StructConstruct { fields, .. } => Some(fields),
        _ => None,
    }
}

fn projection(value: &mir::Expr) -> Option<(mir::LocalId, u32)> {
    if let mir::ExprKind::FieldAccess { receiver, index } = &value.kind
        && let mir::ExprKind::Local(local) = receiver.kind
    {
        Some((local, *index))
    } else {
        None
    }
}

struct Storage<'a> {
    locals: &'a mut la_arena::Arena<mir::Local>,
    function: mir::FunctionId,
    owner: CallableMaterialization,
    registry: &'a mut LocalValueRegistry,
}

impl Storage<'_> {
    fn local(&mut self, name: String, ty: mir::Type, mutable: bool) -> mir::LocalId {
        let local = self.locals.alloc(mir::Local {
            debug_variable: Default::default(),
            name,
            ty,
            mutable,
        });
        self.registry.record_generated_local(
            self.function,
            local,
            self.owner,
            StructuralDefinitionSiteRole::SyntheticValue,
            SyntheticLocalRole::Temporary,
        );
        local
    }
}

pub(super) fn run(module: &mut mir::Module, registry: &mut LocalValueRegistry) {
    let ids: Vec<_> = module.functions.iter().map(|(id, _)| id).collect();
    for id in ids {
        let Some(owner) = inline::owner(module, id) else {
            continue;
        };
        let function = &mut module.functions[id];
        if !function
            .body
            .locals
            .iter()
            .any(|(_, l)| matches!(l.ty, mir::Type::Struct(_) | mir::Type::Tuple(_)))
        {
            continue;
        }
        address::run(id, function, owner, registry);
        let crosses_call_or_poll = function.gc_effect == mir::GcEffect::Managed
            && (!function.body.loop_header_polls.is_empty()
                || function.body.blocks.iter().any(|(_, block)| {
                    block
                        .statements
                        .iter()
                        .any(|s| matches!(s.kind, mir::StatementKind::Call(_)))
                }));
        let uses = uses::collect(function);
        let mut entry_fields = Vec::new();
        let locals: Vec<_> = function.body.locals.iter().map(|(id, _)| id).collect();
        let mut fields: Vec<Option<Fields>> = locals.iter().map(|_| None).collect();
        let mut storage = Storage {
            locals: &mut function.body.locals,
            function: id,
            owner,
            registry,
        };
        let mut changed = false;
        for (local, usage) in locals.into_iter().zip(uses) {
            if usage.keep_storage || usage.projections == 0 || (!usage.parameter && !usage.defined)
            {
                continue;
            }
            let source = &storage.locals[local];
            let ty = source.ty.clone();
            let mutable = source.mutable;
            if usage.parameter
                && (usage.defined
                    || usage.reads != usage.projections
                    || !crosses_call_or_poll
                    || crate::types::mir_type_gc_free(&ty, &module.structs, &module.enums))
            {
                continue;
            }
            let types: Vec<_> = match &ty {
                mir::Type::Tuple(elements) => elements.clone(),
                mir::Type::Struct(id) => match &module.structs[*id].representation {
                    mir::StructRepresentation::Declared(s) => {
                        s.fields.iter().map(|f| f.ty.clone()).collect()
                    }
                    _ => continue,
                },
                _ => continue,
            };
            if usage.parameter && usage.fields.len() == types.len() {
                continue;
            }
            let slots: Vec<_> = types
                .into_iter()
                .enumerate()
                .map(|(field, ty)| {
                    (usage.reads != usage.projections || usage.fields.contains(&(field as u32)))
                        .then(|| {
                            storage.local(
                                format!("$value.{}.field.{field}", index(local)),
                                ty,
                                mutable,
                            )
                        })
                })
                .collect();
            if usage.parameter {
                for (field, slot) in slots
                    .iter()
                    .enumerate()
                    .filter_map(|(i, slot)| slot.map(|slot| (i, slot)))
                {
                    entry_fields.push(mir::Statement {
                        debug_origin: mir::DebugOrigin::Generated,
                        span: mir::SourceSpan::new(0, 0).expect("synthetic span is ordered"),
                        kind: mir::StatementKind::ValDecl {
                            local: slot,
                            init: mir::Expr::new(
                                storage.locals[slot].ty.clone(),
                                mir::ExprKind::FieldAccess {
                                    receiver: Box::new(mir::Expr::local(local, ty.clone())),
                                    index: field as u32,
                                },
                            ),
                        },
                    });
                }
            }
            fields[index(local)] = Some(Fields { ty, slots });
            changed = true;
        }
        if !changed {
            continue;
        }
        for (_, block) in function.body.blocks.iter_mut() {
            for mut statement in std::mem::take(&mut block.statements) {
                if !storage.split(&statement, &fields, &mut block.statements) {
                    mir::visit_statement_exprs_mut(&mut statement, &mut |e| {
                        rewrite(e, &fields, storage.locals)
                    });
                    block.statements.push(statement);
                }
            }
            mir::visit_terminator_exprs_mut(&mut block.terminator, &mut |e| {
                rewrite(e, &fields, storage.locals)
            });
        }
        function.body.blocks[function.body.entry]
            .statements
            .splice(0..0, entry_fields);
    }
}

fn rewrite(expr: &mut mir::Expr, fields: &[Option<Fields>], locals: &la_arena::Arena<mir::Local>) {
    if let Some((local, field)) = projection(expr)
        && let Some(Some(value)) = fields.get(index(local))
    {
        let slot = value.slots[field as usize].expect("observed field has storage");
        expr.kind = mir::ExprKind::Local(slot);
    } else if let mir::ExprKind::Local(local) = expr.kind
        && let Some(Some(value)) = fields.get(index(local))
    {
        let args = value
            .slots
            .iter()
            .map(|slot| {
                let slot = slot.expect("whole value use retains every field");
                mir::Expr::local(slot, locals[slot].ty.clone())
            })
            .collect();
        expr.kind = match &value.ty {
            mir::Type::Struct(id) => mir::ExprKind::StructConstruct {
                struct_id: *id,
                fields: args,
            },
            mir::Type::Tuple(_) => mir::ExprKind::TupleLiteral(args),
            _ => unreachable!("only declared value aggregates are split"),
        };
    }
}

fn total_read(expr: &mir::Expr) -> bool {
    matches!(
        expr.kind,
        mir::ExprKind::Local(_)
            | mir::ExprKind::IntegerLiteral(_)
            | mir::ExprKind::BoolLiteral(_)
            | mir::ExprKind::UnitLiteral
    ) || matches!(&expr.kind, mir::ExprKind::FieldAccess { receiver, .. }
            if matches!(receiver.kind, mir::ExprKind::Local(_)) && matches!(receiver.ty, mir::Type::Struct(_) | mir::Type::Tuple(_)))
}

impl Storage<'_> {
    fn split(
        &mut self,
        statement: &mir::Statement,
        fields: &[Option<Fields>],
        out: &mut Vec<mir::Statement>,
    ) -> bool {
        let (local, value, assign) = match &statement.kind {
            mir::StatementKind::ValDecl { local, init } => (*local, init, false),
            mir::StatementKind::Assign { local, value } => (*local, value, true),
            _ => return false,
        };
        let Some(target) = &fields[index(local)] else {
            return false;
        };
        let emit = |out: &mut Vec<_>, kind| {
            out.push(mir::Statement {
                kind,
                span: statement.span,
                debug_origin: statement.debug_origin.clone(),
            })
        };
        let mut updates = Vec::new();
        for (field, slot) in target.slots.iter().copied().enumerate() {
            let mut expr = if let Some(args) = constructor(value) {
                args[field].clone()
            } else if let Some(slot) = slot {
                mir::Expr::new(
                    self.locals[slot].ty.clone(),
                    mir::ExprKind::FieldAccess {
                        receiver: Box::new(value.clone()),
                        index: field as u32,
                    },
                )
            } else {
                continue;
            };
            if projection(&expr) == Some((local, field as u32))
                || (slot.is_none() && total_read(&expr))
            {
                continue;
            }
            mir::visit_expr_mut(&mut expr, &mut |e| rewrite(e, fields, self.locals));
            updates.push((slot, expr));
        }
        // A throwing RHS or a swap must still see the complete previous snapshot.
        let snapshot = assign && updates.len() > 1;
        let mut commit = Vec::new();
        for (slot, expr) in updates {
            let Some(slot) = slot else {
                emit(out, mir::StatementKind::Expr(expr));
                continue;
            };
            if snapshot {
                let tmp = self.local(
                    format!("$value.update.{}", self.locals.len()),
                    expr.ty.clone(),
                    false,
                );
                commit.push((slot, mir::Expr::local(tmp, expr.ty.clone())));
                emit(
                    out,
                    mir::StatementKind::ValDecl {
                        local: tmp,
                        init: expr,
                    },
                );
            } else if assign {
                emit(
                    out,
                    mir::StatementKind::Assign {
                        local: slot,
                        value: expr,
                    },
                );
            } else {
                emit(
                    out,
                    mir::StatementKind::ValDecl {
                        local: slot,
                        init: expr,
                    },
                );
            }
        }
        for (local, value) in commit {
            emit(out, mir::StatementKind::Assign { local, value });
        }
        true
    }
}
