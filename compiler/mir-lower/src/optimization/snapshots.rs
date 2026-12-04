//! Reuse evaluated storage fields and boxes of an exact immutable snapshot.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use scoop_identity::{StructuralDefinitionSiteRole, SyntheticLocalRole};

use super::{flow, graph::index, inline, mir, simplify};
use crate::local_values::LocalValueRegistry;

mod availability;
mod fields;
mod versions;

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
enum Position {
    Entry,
    Statement(usize),
    End,
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
struct Site {
    block: mir::BlockId,
    position: Position,
}

impl Site {
    fn entry(block: mir::BlockId) -> Self {
        Self {
            block,
            position: Position::Entry,
        }
    }
    fn statement(block: mir::BlockId, i: usize) -> Self {
        Self {
            block,
            position: Position::Statement(i),
        }
    }
    fn end(block: mir::BlockId) -> Self {
        Self {
            block,
            position: Position::End,
        }
    }
}

type BoxId = usize;
type Available = BTreeSet<BoxId>;

#[derive(Default)]
struct Uses {
    // One entry per Box expression, in the MIR visitor's order.
    operands: Vec<Option<BoxId>>,
    producer: Option<BoxId>,
}

#[derive(Default)]
struct Boxes {
    types: Vec<mir::Type>,
    sites: HashMap<Site, Uses>,
    resets: HashMap<Site, Vec<BoxId>>,
}

fn assignment(stmt: &mir::Statement) -> Option<&mir::Expr> {
    match &stmt.kind {
        mir::StatementKind::ValDecl { init, .. }
        | mir::StatementKind::Assign { value: init, .. } => Some(init),
        _ => None,
    }
}

// These reads can disappear together with a redundant allocation. Opaque
// computations producing a ZST are evaluated explicitly at their original site.
pub(super) fn total(expr: &mir::Expr) -> bool {
    match &expr.kind {
        mir::ExprKind::Local(_)
        | mir::ExprKind::UnitLiteral
        | mir::ExprKind::IntegerLiteral(_)
        | mir::ExprKind::FloatLiteral(_)
        | mir::ExprKind::BoolLiteral(_)
        | mir::ExprKind::CharLiteral(_) => true,
        mir::ExprKind::FieldAccess { receiver, .. } => {
            matches!(receiver.ty, mir::Type::Struct(_) | mir::Type::Tuple(_)) && total(receiver)
        }
        mir::ExprKind::VariantPayloadProject { operand, .. }
        | mir::ExprKind::EnumField { operand, .. }
        | mir::ExprKind::EnumTag(operand) => total(operand),
        mir::ExprKind::TupleLiteral(fields) | mir::ExprKind::StructConstruct { fields, .. } => {
            fields.iter().all(total)
        }
        _ => false,
    }
}

fn view(value: mir::Expr, ty: &mir::Type) -> mir::Expr {
    if &value.ty == ty {
        return value;
    }
    mir::Expr::new(
        ty.clone(),
        mir::ExprKind::Retype {
            operand: Box::new(value),
            ty: Box::new(ty.clone()),
        },
    )
}

pub(super) fn run(module: &mut mir::Module, registry: &mut LocalValueRegistry) {
    let types = flow::ModuleTypes::new(module);
    let ids: Vec<_> = module.functions.iter().map(|(id, _)| id).collect();
    for id in ids {
        let function = &module.functions[id];
        let (fields, boxes) = fields::candidates(&function.body);
        if !fields && !boxes {
            continue;
        }
        let Some(owner) = inline::owner(module, id) else {
            continue;
        };
        let mut versions = versions::Versions::new(&module.structs, &function.body);
        let incoming = versions.solve(function);
        let boxes = boxes.then(|| Boxes::collect(function, &mut versions, &incoming));
        if fields {
            fields::reuse(&mut module.functions[id].body, &mut versions, incoming);
        }
        let Some(boxes) = boxes else { continue };
        let function = &module.functions[id];
        let (used, hits) = boxes.replacements(&function.body);
        if used.is_empty() {
            continue;
        }
        let function = &mut module.functions[id];
        let mut slots = HashMap::new();
        for key in used {
            let ty = boxes.types[key].clone();
            let local = function.body.locals.alloc(mir::Local {
                name: format!("$box.{key}"),
                ty: ty.clone(),
                mutable: true,
                debug_variable: Default::default(),
            });
            registry.record_generated_local(
                id,
                local,
                owner,
                StructuralDefinitionSiteRole::SyntheticValue,
                SyntheticLocalRole::Temporary,
            );
            slots.insert(key, mir::Expr::local(local, ty));
        }
        for (id, block) in function.body.blocks.iter_mut() {
            for (i, mut stmt) in std::mem::take(&mut block.statements)
                .into_iter()
                .enumerate()
            {
                let site = Site::statement(id, i);
                if let Some(uses) = boxes.sites.get(&site) {
                    let producer = uses.producer.filter(|k| slots.contains_key(k));
                    if let Some(key) = producer {
                        let value = match &mut stmt.kind {
                            mir::StatementKind::ValDecl { init, .. }
                            | mir::StatementKind::Assign { value: init, .. } => init,
                            _ => unreachable!("producer is a local definition"),
                        };
                        let slot = &slots[&key];
                        let read = view(slot.clone(), &value.ty)
                            .with_debug_origin(value.debug_origin.clone());
                        let original = std::mem::replace(value, read);
                        let kind = if hits.get(&site).is_some_and(|h| h.contains(&key)) {
                            let mir::ExprKind::Box(payload) = original.kind else {
                                unreachable!("box producer")
                            };
                            (!total(&payload)).then_some(mir::StatementKind::Expr(*payload))
                        } else {
                            let mir::ExprKind::Local(local) = slot.kind else {
                                unreachable!("cache local")
                            };
                            Some(mir::StatementKind::Assign {
                                local,
                                value: view(original, &slot.ty),
                            })
                        };
                        if let Some(kind) = kind {
                            block.statements.push(mir::Statement {
                                kind,
                                span: stmt.span,
                                debug_origin: stmt.debug_origin.clone(),
                            });
                        }
                    } else if let Some(hit) = hits.get(&site) {
                        mir::visit_statement_exprs_mut(&mut stmt, &mut replace(uses, hit, &slots));
                    }
                }
                block.statements.push(stmt);
            }
            let end = Site::end(id);
            if let Some(hit) = hits.get(&end) {
                mir::visit_terminator_exprs_mut(
                    &mut block.terminator,
                    &mut replace(&boxes.sites[&end], hit, &slots),
                );
            }
        }
        let body = simplify::body_with_copies(module, &module.functions[id], types);
        module.functions[id].body = body;
    }
}

fn replace<'a>(
    uses: &'a Uses,
    hits: &'a Available,
    slots: &'a HashMap<BoxId, mir::Expr>,
) -> impl FnMut(&mut mir::Expr) + 'a {
    let mut operands = uses.operands.iter();
    move |e: &mut mir::Expr| {
        if let mir::ExprKind::Box(payload) = &e.kind {
            let key = operands.next().expect("matching box occurrence");
            if let Some(key) = key.filter(|key| hits.contains(key)) {
                // Replacing an outer expression also skips its original children.
                mir::visit_expr(payload, &mut |inner| {
                    if matches!(inner.kind, mir::ExprKind::Box(_)) {
                        operands.next();
                    }
                });
                *e = view(slots[&key].clone(), &e.ty).with_debug_origin(e.debug_origin.clone());
            }
        }
    }
}
