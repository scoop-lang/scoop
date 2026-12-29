//! Public core properties are ordinary getters in source HIR. Resolve the
//! selected accessor on the exact built-in owner, including imported members.
use super::*;

pub(super) enum Getter {
    Length,
    Presence(bool),
}

pub(super) fn core_getter<'a>(state: &Lowerer, value: &'a Expr) -> Option<(Getter, &'a Expr)> {
    let E::MethodCall {
        receiver,
        callee: hir::MethodCallee::Callable(target),
        args,
    } = &value.kind
    else {
        return None;
    };
    if !args.is_empty() {
        return None;
    }
    let option = state.as_option(receiver.ty).is_some();
    if !option && state.array_type_info(receiver.ty).is_none() {
        return None;
    }
    let name = match target {
        hir::CallableTarget::Application(id) => {
            let template = state.imported_generic_applications[*id].template;
            let hir::ImportedCallableTemplateOrigin::Nominal {
                declaration: hir::DefaultCallableDeclarationV1::PropertyAccessor(accessor),
                ..
            } = state.imported_generic_templates[template].declaration
            else {
                return None;
            };
            let deps = state.dependencies.as_ref()?;
            let property = deps.property_for_accessor(accessor)?;
            if property.accessors().getter() != accessor
                || property.owner().nominal_owner()? != state.imported_nominal_owner(receiver.ty)?
            {
                return None;
            }
            deps.property_name(property.declaration())?
        }
        hir::CallableTarget::Local(call) => {
            let id = state.callable_function_id(*call);
            if !state
                .function_files
                .get(&id)
                .is_some_and(|file| state.source_is_core(*file))
            {
                return None;
            }
            state.properties.iter().find_map(|(_, property)| {
                if !matches!(
                    property.owner,
                    hir::PropertyOwner::Class(_) | hir::PropertyOwner::Enum(_)
                ) {
                    return None;
                }
                let getter = property.capability.getter();
                match state.property_getters[getter].implementation {
                    hir::PropertyAccessorImplementation::Body(f) if f == id => {
                        Some(property.name.as_str())
                    }
                    _ => None,
                }
            })?
        }
        hir::CallableTarget::Dependency(_) => return None,
    };
    let getter = match (option, name) {
        (false, "size") => Getter::Length,
        (true, "isSome") => Getter::Presence(true),
        (true, "isNone") => Getter::Presence(false),
        _ => return None,
    };
    Some((getter, receiver))
}

// The public Array operators are final inline wrappers over the checked
// intrinsics. A List view, inherited constraint or extension with the same
// spelling must retain its full contract.
pub(super) fn index_wrapper(state: &Lowerer, value: &Expr) -> Option<Site> {
    let E::MethodCall {
        receiver,
        callee: hir::MethodCallee::Callable(target),
        args,
    } = &value.kind
    else {
        return None;
    };
    let expected = match args.len() {
        1 => hir::OperatorKind::Get,
        2 => hir::OperatorKind::Set,
        _ => return None,
    };
    if !matches!(
        state.types[args[0].ty],
        hir::Type::Integer(hir::IntegerKind::SIGNED_64)
    ) {
        return None;
    }
    let array = state.array_type_info(receiver.ty)?;
    let exact = match target {
        hir::CallableTarget::Local(call) => {
            let id = state.callable_function_id(*call);
            let owner = match array.kind {
                crate::types::ArrayKind::Mutable => hir::IntrinsicTypeKind::MutableArray,
                crate::types::ArrayKind::Immutable => hir::IntrinsicTypeKind::Array,
            };
            state.function_has_intrinsic_owner(id, owner)
                && state.functions[id].modifiers.operator == Some(expected)
                && state.functions[id].inline_hint
        }
        hir::CallableTarget::Application(id) => {
            let template = state.imported_generic_applications[*id].template;
            let selected = &state.imported_generic_templates[template].signature;
            selected.modifiers.operator == Some(expected)
                && selected.inline_hint
                && matches!(selected.declaration,
                    hir::ImportedCallableTemplateOrigin::Nominal {
                        owner,
                        dispatch: hir::DeclaredMethodDispatch::Direct,
                        ..
                    } if Some(owner) == state.imported_nominal_owner(receiver.ty))
        }
        hir::CallableTarget::Dependency(_) => false,
    };
    exact
        .then(|| Site::index(value, receiver, &args[0]))
        .flatten()
}
