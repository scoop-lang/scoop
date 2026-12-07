//! Replace repeated pure field projections by a local holding the same dynamic value.

use super::{Site, assignment, index, mir, total, versions};
use std::collections::{BTreeSet, HashMap, HashSet};

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub(super) enum Projection {
    Field(u32),
    Payload(u32, u32),
    Tag,
}

impl Projection {
    pub(super) fn of(expr: &mir::Expr) -> Option<(Self, &mir::Expr)> {
        match &expr.kind {
            mir::ExprKind::FieldAccess { receiver, index }
                if matches!(receiver.ty, mir::Type::Struct(_) | mir::Type::Tuple(_)) =>
            {
                Some((Self::Field(*index), receiver))
            }
            mir::ExprKind::EnumField {
                operand,
                variant,
                index,
            } => Some((Self::Payload(*variant, *index), operand)),
            mir::ExprKind::VariantPayloadProject { field, operand } => Some((
                Self::Payload(field.variant().variant_index(), field.field_index()),
                operand,
            )),
            mir::ExprKind::EnumTag(operand) => Some((Self::Tag, operand)),
            _ => None,
        }
    }
}

/// A repeated field index only selects functions to analyze. The rewrite uses
/// the full source value number, field/variant path and exact result type.
pub(super) fn candidates(body: &mir::Body) -> (bool, bool) {
    let mut saved = HashSet::new();
    let mut counts = HashMap::<Projection, usize>::new();
    let mut boxes = 0;
    for (_, block) in body.blocks.iter() {
        for stmt in &block.statements {
            if let Some((p, _)) = assignment(stmt).and_then(Projection::of) {
                saved.insert(p);
            }
        }
        mir::visit_block_exprs(block, &mut |e| {
            boxes += usize::from(matches!(e.kind, mir::ExprKind::Box(_)));
            if let Some((p, _)) = Projection::of(e) {
                *counts.entry(p).or_default() += 1;
            }
        });
    }
    (
        saved.iter().any(|p| counts.get(p).is_some_and(|&n| n > 1)),
        boxes >= 2,
    )
}

pub(super) fn reuse(
    body: &mut mir::Body,
    versions: &mut versions::Versions<'_>,
    incoming: Vec<Option<versions::State>>,
) {
    let locals = &body.locals;
    for ((id, block), state) in body.blocks.iter_mut().zip(incoming) {
        let Some(mut state) = state else { continue };
        let mut holders: HashMap<versions::Id, BTreeSet<mir::LocalId>> = HashMap::new();
        for ((local, _), &name) in locals.iter().zip(&state) {
            if let Some(name) = name.filter(|n| versions.values[*n].projection) {
                holders.entry(name).or_default().insert(local);
            }
        }
        let replace =
            |e: &mut mir::Expr,
             names: &mut versions::Versions<'_>,
             state: &versions::State,
             holders: &HashMap<versions::Id, BTreeSet<mir::LocalId>>| {
                if Projection::of(e).is_some()
                    && total(e)
                    && let Some(name) = names.read(e, state)
                    && let Some(local) = holders
                        .get(&name)
                        .and_then(|ids| ids.iter().find(|id| locals[**id].ty == e.ty))
                {
                    e.kind = mir::ExprKind::Local(*local);
                }
            };
        for (i, stmt) in block.statements.iter_mut().enumerate() {
            if !holders.is_empty() {
                mir::visit_statement_exprs_mut(stmt, &mut |e| {
                    replace(e, versions, &state, &holders)
                });
            }
            if let Some(local) = crate::optimization::allocation::defined_local(stmt) {
                let old = state[index(local)];
                versions.write(Site::statement(id, i), stmt, &mut state);
                let new = state[index(local)];
                if new == old {
                    continue;
                }
                if let Some(old) = old
                    && let Some(ids) = holders.get_mut(&old)
                {
                    ids.remove(&local);
                    if ids.is_empty() {
                        holders.remove(&old);
                    }
                }
                if let Some(new) = new.filter(|n| versions.values[*n].projection) {
                    holders.entry(new).or_default().insert(local);
                }
            }
        }
        if !holders.is_empty() {
            mir::visit_terminator_exprs_mut(&mut block.terminator, &mut |e| {
                replace(e, versions, &state, &holders)
            });
        }
    }
}
