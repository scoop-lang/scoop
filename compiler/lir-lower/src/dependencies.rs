//! Dependency references taken from the complete MIR graph.

use scoop_lir as lir;
use scoop_mir as mir;

use scoop_identity::{ConeIdentity, PersistentInitializationUnitId, RepresentationRole};

#[derive(Debug)]
pub enum Error {
    MissingLayout(scoop_identity::PersistentExactTypeId),
    ImmortalIdentity(scoop_wire::HashError),
}

pub fn native(
    input: &mir::ConeMirInput,
    dependencies: &[&lir::LayoutAbiExportConstituentsV1],
    initialization: impl IntoIterator<Item = (ConeIdentity, PersistentInitializationUnitId)>,
) -> Result<lir::NativeDependencyRequests, Error> {
    let mut roots = Vec::new();
    let mut physical = Vec::new();
    for shape in input
        .materialization()
        .dependency_generated_nominal_shapes()
    {
        roots.push(lir::LayoutAbiDependencyV1::new(
            shape.provider(),
            match shape.location() {
                mir::GeneratedExactTypeLocation::Context(_) => {
                    lir::LayoutAbiSemanticTargetV1::Descriptor(shape.exact())
                }
                _ => lir::LayoutAbiSemanticTargetV1::ShapeSupport(shape.source()),
            },
        ));
        physical.push((
            shape.provider(),
            lir::ExternalStrongShapeSubjectV1::TypeDescriptor(shape.exact()),
        ));
    }
    let immortal_types: std::collections::BTreeSet<_> = input
        .materialization()
        .immortals()
        .iter()
        .map(|id| match &input.module().immortals[*id].value {
            mir::ImmortalConstValue::String(_) => mir::Type::String,
            mir::ImmortalConstValue::ByteArray { array_type, .. }
            | mir::ImmortalConstValue::EmbeddedFileArray { array_type, .. } => {
                mir::Type::Class(*array_type)
            }
        })
        .collect();
    for source in input.module().meta.source_exact_types.iter() {
        if !matches!(
            source.ty(),
            mir::Type::String | mir::Type::Class(_) | mir::Type::Interface(_)
        ) {
            continue;
        }
        let mir::SourceExactTypeOwner::Cone(provider) = source.owner() else {
            continue;
        };
        if provider == input.module().cone {
            continue;
        }
        let exact = source.identity_record().id();
        roots.push(lir::LayoutAbiDependencyV1::new(
            provider,
            lir::LayoutAbiSemanticTargetV1::Descriptor(exact),
        ));
        physical.push((
            provider,
            lir::ExternalStrongShapeSubjectV1::TypeDescriptor(exact),
        ));
        if immortal_types.contains(source.ty()) {
            physical.push((
                provider,
                lir::ExternalStrongShapeSubjectV1::TypeRegistration(exact),
            ));
        }
    }
    for ty in input
        .module()
        .globals
        .iter()
        .filter(|(_, global)| matches!(global.storage, mir::GlobalStorage::Managed { .. }))
        .map(|(_, global)| &global.ty)
        .chain(
            matches!(
                input.module().output,
                mir::MirOutput::Executable { .. } | mir::MirOutput::NativeApp { .. }
            )
            .then_some(&mir::Type::Any),
        )
    {
        let Some(source) = input.module().meta.source_exact_types.get(ty) else {
            continue;
        };
        let mir::SourceExactTypeOwner::Cone(provider) = source.owner() else {
            continue;
        };
        if provider == input.module().cone {
            continue;
        }
        let exact = source.identity_record().id();
        let role = value_role(input.module(), ty);
        let layout = dependencies
            .iter()
            .find(|dependency| dependency.provider() == provider)
            .and_then(|dependency| dependency.layouts().find_exact_role(exact, role))
            .ok_or(Error::MissingLayout(exact))?;
        roots.push(lir::LayoutAbiDependencyV1::new(
            provider,
            lir::LayoutAbiSemanticTargetV1::Layout(layout.identity().layout()),
        ));
        physical.push((
            provider,
            lir::ExternalStrongShapeSubjectV1::Scan(layout.scan()),
        ));
    }
    physical.extend(input.module().globals.iter().filter_map(|(_, global)| {
        let mir::GlobalStorage::Imported { provider, storage } = global.storage else {
            return None;
        };
        Some((
            provider,
            lir::ExternalStrongShapeSubjectV1::StaticStorage(storage),
        ))
    }));
    for callable in input.materialization().external_callable_roots() {
        let provider = callable.provider();
        let target = callable.implementation();
        if dependencies.iter().any(|dependency| {
            dependency.provider() == provider && dependency.callables().get(target).is_some()
        }) {
            roots.push(lir::LayoutAbiDependencyV1::new(
                provider,
                lir::LayoutAbiSemanticTargetV1::Callable(
                    scoop_identity::CallableDefinitionOwner::Strong(target),
                ),
            ));
            physical.push((
                provider,
                lir::ExternalStrongShapeSubjectV1::Callable(
                    scoop_identity::CallableDefinitionOwner::Strong(target),
                ),
            ));
        }
    }
    for (id, class) in input.module().classes.iter() {
        let ty = if matches!(
            class.representation,
            mir::ClassRepresentation::Intrinsic(mir::IntrinsicClassRepresentation::String)
        ) {
            mir::Type::String
        } else {
            mir::Type::Class(id)
        };
        if input.materialization().source_nominal_shape(&ty).is_none()
            && input
                .materialization()
                .generated_nominal_shape(mir::GeneratedExactTypeLocation::Class(id))
                .is_none()
        {
            continue;
        }
        for slot in class
            .vtable
            .iter()
            .chain(class.itables.iter().flat_map(|table| &table.slots))
        {
            if let mir::TableSlot::External(callable) = slot {
                let reference = input.module().meta.external_callables[*callable].reference();
                physical.push((
                    reference.provider(),
                    lir::ExternalStrongShapeSubjectV1::Callable(
                        scoop_identity::CallableDefinitionOwner::Strong(reference.implementation()),
                    ),
                ));
            }
        }
    }
    physical.extend(initialization.into_iter().map(|(provider, unit)| {
        (
            provider,
            lir::ExternalStrongShapeSubjectV1::InitializationRegistration(unit),
        )
    }));
    for &id in input.materialization().immortals() {
        let immortal = &input.module().immortals[id];
        if let mir::ImmortalConstSource::Imported(provider) = immortal.source {
            physical.push((
                provider,
                lir::ExternalStrongShapeSubjectV1::ImmortalObject(
                    scoop_identity::PersistentImmortalObjectId::from_key(&immortal.identity)
                        .map_err(Error::ImmortalIdentity)?,
                ),
            ));
        }
    }
    roots.sort_unstable();
    roots.dedup();
    physical.sort_unstable();
    physical.dedup();
    Ok(lir::NativeDependencyRequests { roots, physical })
}

/// The same value role is used when selecting and consuming an imported layout.
pub(crate) fn value_role(module: &mir::Module, ty: &mir::Type) -> RepresentationRole {
    match ty {
        mir::Type::Struct(id)
            if matches!(
                &module.structs[*id].representation,
                mir::StructRepresentation::Declared(mir::DeclaredStruct {
                    c_layout: Some(_),
                    ..
                })
            ) =>
        {
            RepresentationRole::CValue
        }
        mir::Type::FunPtr(_) | mir::Type::GcLeafFunPtr(_) => {
            RepresentationRole::NativeFunctionPointer
        }
        _ => RepresentationRole::ManagedValue,
    }
}

pub(crate) fn wasm<'a>(
    input: &mir::ConeMirInput,
    target: lir::wasm::GcTarget,
    libraries: &'a [lir::wasm::Library],
) -> Result<
    std::collections::HashMap<ConeIdentity, &'a lir::wasm::Interface>,
    crate::LirLoweringError,
> {
    let mut dependencies = std::collections::HashMap::new();
    for library in libraries {
        if library.target != target.id
            || dependencies
                .insert(library.provider, &library.interface)
                .is_some()
        {
            return Err(crate::StorageLoweringError::InvalidRepresentation(
                "ambiguous or incompatible Wasm library",
            )
            .into());
        }
    }
    if dependencies.contains_key(&input.module().cone) {
        return Err(crate::StorageLoweringError::InvalidRepresentation(
            "Wasm library imports its own Cone",
        )
        .into());
    }
    Ok(dependencies)
}
