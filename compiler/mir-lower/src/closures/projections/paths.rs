//! A path crosses only stored fields of ordinary values. Loading through a
//! managed reference, executing a getter, and atomic access remain in the invoke.

use super::*;
pub(super) type Path = Vec<u32>;

pub(super) fn fields<'a>(
    ty: &'a mir::Type,
    structs: &'a Arena<mir::StructDef>,
) -> Option<Vec<&'a mir::Type>> {
    match ty {
        mir::Type::Tuple(elements) => Some(elements.iter().collect()),
        mir::Type::Struct(id) => match &structs[*id].representation {
            mir::StructRepresentation::Declared(value) => {
                Some(value.fields.iter().map(|f| &f.ty).collect())
            }
            _ => None,
        },
        _ => None,
    }
}

pub(super) fn source<'a>(
    expr: &'a mir::Expr,
    structs: &Arena<mir::StructDef>,
) -> Option<(Key, Path, &'a mir::Expr)> {
    let mut current = expr;
    let mut path = Vec::new();
    loop {
        match &current.kind {
            mir::ExprKind::ClosureCapture { class, index, .. } => {
                path.reverse();
                return Some(((*class, *index), path, current));
            }
            mir::ExprKind::FieldAccess { receiver, index }
                if fields(&receiver.ty, structs).is_some() =>
            {
                path.push(*index);
                current = receiver;
            }
            _ => return None,
        }
    }
}

pub(super) fn retention(
    ty: &mir::Type,
    structs: &Arena<mir::StructDef>,
    enums: &Arena<mir::EnumDef>,
    path: &mut Path,
    needed: &mut BTreeSet<Path>,
) {
    if crate::types::mir_type_gc_free(ty, structs, enums) {
        return;
    }
    if let Some(fields) = fields(ty, structs) {
        for (index, field) in fields.into_iter().enumerate() {
            path.push(index as u32);
            retention(field, structs, enums, path, needed);
            path.pop();
        }
    } else {
        needed.insert(path.clone());
    }
}

pub(super) fn field_type<'a>(
    mut ty: &'a mir::Type,
    path: &[u32],
    structs: &'a Arena<mir::StructDef>,
) -> &'a mir::Type {
    for &index in path {
        ty = fields(ty, structs).expect("projected value has stored fields")[index as usize];
    }
    ty
}

pub(super) fn project(
    mut expr: mir::Expr,
    path: &[u32],
    structs: &Arena<mir::StructDef>,
) -> mir::Expr {
    for &index in path {
        let ty = field_type(&expr.ty, &[index], structs).clone();
        let origin = expr.debug_origin.clone();
        expr = mir::Expr::new(
            ty,
            mir::ExprKind::FieldAccess {
                receiver: Box::new(expr),
                index,
            },
        )
        .with_debug_origin(origin);
    }
    expr
}
