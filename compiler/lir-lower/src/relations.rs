//! Source subtyping is independent of the implementation of dynamic dispatch.
//! Only signatures observable through a closure or a dynamic test need descriptors.
use super::*;
use lir::TypeDescriptorRelations as Relations;

pub(crate) fn signature<T>(
    signature: &mir::FunctionType,
    reference: impl Fn(&mir::Type) -> StorageResult<T>,
) -> StorageResult<Relations<Option<T>>> {
    let operand = |ty: &mir::Type| {
        (!matches!(ty, mir::Type::Any))
            .then(|| reference(ty))
            .transpose()
    };
    Ok(Relations::Signature {
        is_suspend: signature.is_suspend,
        parameters: signature
            .parameters()
            .map(&operand)
            .collect::<StorageResult<_>>()?,
        result: operand(&signature.return_type)?,
    })
}

pub(crate) fn interface<T>(
    module: &mir::Module,
    definition: &mir::InterfaceDef,
    reference: impl Fn(mir::InterfaceId) -> T,
) -> Relations<Option<T>> {
    let mut parents = definition
        .parents
        .iter()
        .map(|&id| {
            (
                exact_type_record(module, &mir::Type::Interface(id)).id(),
                Some(reference(id)),
            )
        })
        .collect::<Vec<_>>();
    parents.sort_unstable_by_key(|(exact, _)| *exact);
    Relations::Interface {
        parents: parents.into_iter().map(|(_, r)| r).collect(),
    }
}

pub(crate) fn class<T>(def: &mir::ClassDef) -> Relations<T> {
    if matches!(
        def.representation,
        mir::ClassRepresentation::Intrinsic(mir::IntrinsicClassRepresentation::Nothing)
    ) {
        Relations::Bottom
    } else {
        Relations::Absent
    }
}

pub(crate) fn required_function_types(
    module: &mir::Module,
    roots: &IdentityRoots<'_>,
) -> Vec<mir::FunctionTypeId> {
    let mut required = std::collections::HashSet::new();
    for (class, closure) in module.closure_classes.iter() {
        if roots.emits_closure(class) {
            required.insert(closure.function_type);
        }
    }
    for function in module
        .top_level
        .iter()
        .filter(|&&id| roots.emits_function(id))
        .map(|&id| &module.functions[id])
        .chain(module.release_hooks.iter().map(|(_, hook)| &hook.code))
    {
        for (_, block) in function.body.blocks.iter() {
            mir::visit_block_exprs(block, &mut |expression| {
                if let mir::ExprKind::IsInstance { check_ty, .. } = &expression.kind
                    && let mir::Type::Function(function) = check_ty.as_ref()
                {
                    required.insert(*function);
                }
            });
        }
    }
    let mut required = required.into_iter().collect::<Vec<_>>();
    required.sort_unstable_by_key(|function| {
        exact_type_record(module, &mir::Type::Function(*function)).id()
    });
    let mut ordered = Vec::new();
    let mut visited = std::collections::HashSet::new();
    for function in required {
        order_function_type(module, function, &mut visited, &mut ordered);
    }
    ordered
}

fn order_function_type(
    module: &mir::Module,
    function: mir::FunctionTypeId,
    visited: &mut std::collections::HashSet<mir::FunctionTypeId>,
    ordered: &mut Vec<mir::FunctionTypeId>,
) {
    if !visited.insert(function) {
        return;
    }
    let signature = &module.function_types[function];
    for ty in signature.parameters().chain([&signature.return_type]) {
        if let mir::Type::Function(nested) = ty {
            order_function_type(module, *nested, visited, ordered);
        }
    }
    ordered.push(function);
}
