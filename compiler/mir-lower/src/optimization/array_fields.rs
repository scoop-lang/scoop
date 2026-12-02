//! Write only changed fields when a private array element still holds the read snapshot.

mod analysis;

use super::{graph::index, mir};
use analysis::{Analysis, Position};

fn local(expr: &mir::Expr) -> Option<mir::LocalId> {
    match expr.kind {
        mir::ExprKind::Local(id) => Some(id),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Subscript {
    Local(mir::LocalId),
    Literal(u64),
}

impl Subscript {
    fn from(expr: &mir::Expr) -> Option<Self> {
        match expr.kind {
            mir::ExprKind::Local(id) => Some(Self::Local(id)),
            mir::ExprKind::IntegerLiteral(mir::MirIntegerConstant::Signed64(bits)) => {
                Some(Self::Literal(bits))
            }
            _ => None,
        }
    }
}

fn unchanged(
    analysis: &Analysis<'_>,
    array: mir::LocalId,
    subscript: Subscript,
    constructed: Position,
    field: usize,
    value: &mir::Expr,
) -> bool {
    let mir::ExprKind::FieldAccess { receiver, index } = &value.kind else {
        return false;
    };
    if *index as usize != field {
        return false;
    }
    let Some((read, loaded)) = local(receiver).and_then(|id| analysis.definition(id)) else {
        return false;
    };
    matches!(&loaded.kind, mir::ExprKind::ArrayGet { array: source, index, .. }
        if local(source) == Some(array) && Subscript::from(index) == Some(subscript))
        && analysis.undisturbed(read, constructed, array, subscript)
}

fn changed_fields(analysis: &Analysis<'_>, store: Position) -> Option<Vec<(u32, mir::Type)>> {
    let mir::StatementKind::ArraySet {
        array,
        index: subscript,
        value,
        field: None,
        ..
    } = &analysis.statement(store).kind
    else {
        return None;
    };
    let array = local(array)?;
    let subscript = Subscript::from(subscript)?;
    if !analysis.is_private(array) || !analysis.valid_index(subscript) {
        return None;
    }
    let (constructed, value) = analysis.definition(local(value)?)?;
    let mir::ExprKind::StructConstruct { fields, .. } = &value.kind else {
        return None;
    };
    if !analysis.undisturbed(constructed, store, array, subscript) {
        return None;
    }
    let changed: Vec<_> = fields
        .iter()
        .enumerate()
        .filter(|(i, value)| !unchanged(analysis, array, subscript, constructed, *i, value))
        .map(|(i, value)| (i as u32, value.ty.clone()))
        .collect();
    (changed.len() < fields.len()).then_some(changed)
}

pub(super) fn run(module: &mut mir::Module) {
    for (_, function) in module.functions.iter_mut() {
        if !function.body.blocks.values().any(|block| {
            block
                .statements
                .iter()
                .any(|s| matches!(s.kind, mir::StatementKind::ArraySet { .. }))
        }) {
            continue;
        }
        let analysis = Analysis::new(function);
        if !analysis.has_private_array() {
            continue;
        }
        let mut rewrites = Vec::new();
        for (id, block) in function.body.blocks.iter() {
            for i in 0..block.statements.len() {
                let position = Position {
                    block: id,
                    offset: i,
                };
                if let Some(fields) = changed_fields(&analysis, position) {
                    rewrites.push((position, fields));
                }
            }
        }
        // Later rewrites in a block cannot shift an earlier position.
        for (p, fields) in rewrites.into_iter().rev() {
            let statements = &mut function.body.blocks[p.block].statements;
            let original = statements[p.offset].clone();
            statements.splice(
                p.offset..=p.offset,
                fields.into_iter().map(|(i, ty)| {
                    let mut statement = original.clone();
                    let mir::StatementKind::ArraySet { field, value, .. } = &mut statement.kind
                    else {
                        unreachable!("checked array write")
                    };
                    *field = Some(i);
                    *value = mir::Expr::new(
                        ty,
                        mir::ExprKind::FieldAccess {
                            receiver: Box::new(value.clone()),
                            index: i,
                        },
                    )
                    .with_debug_origin(value.debug_origin.clone());
                    statement
                }),
            );
        }
    }
}
