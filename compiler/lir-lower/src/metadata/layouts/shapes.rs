use super::*;

/// Field offsets plus total size and alignment of an aggregate with
/// the given field types: each field sits at the next offset aligned
/// to its own alignment, and the size is rounded up to the aggregate
/// alignment (natural layout, as for LLVM literal structs). Enum
/// shapes come from `enum_shape`, so the same code serves both the
/// representation-computation phase and completed modules.
pub(crate) fn aggregate_shape(
    context: &LoweringContext,
    module: &mir::Module,
    enum_shape: &dyn Fn(mir::EnumId) -> StorageResult<(u64, u64)>,
    fields: &[mir::Type],
) -> StorageResult<(Vec<u64>, u64, u64)> {
    let mut offsets = Vec::with_capacity(fields.len());
    let mut cursor = lir::StorageLayoutCursorV1::new(
        context.target_profile().data_layout(),
        lir::StoragePlacementPolicyV1::Ordinary,
    )?;
    for field in fields {
        let (size, align) = size_align(context, module, enum_shape, field)?;
        let geometry =
            lir::StorageGeometryV1::new(context.target_profile().data_layout(), size, align)?;
        offsets.push(cursor.push(geometry)?.offset());
    }
    let geometry = cursor.finish()?;
    Ok((offsets, geometry.size(), geometry.alignment().get()))
}

/// Exact layout of one named struct. Ordinary structs use natural field
/// alignment. `@CLayout(packed = N)` caps each field's access alignment at
/// `N`; `aligned = N` raises (but never lowers) the aggregate alignment.
pub(crate) fn struct_shape(
    context: &LoweringContext,
    module: &mir::Module,
    enum_shape: &dyn Fn(mir::EnumId) -> StorageResult<(u64, u64)>,
    definition: &mir::StructDef,
) -> StorageResult<(Vec<lir::FieldLayout>, u64, u64)> {
    match &definition.representation {
        mir::StructRepresentation::Declared(declared) => {
            declared_struct_shape(context, module, enum_shape, declared)
        }
        mir::StructRepresentation::Intrinsic(intrinsic) => {
            let (size, align) = intrinsic_struct_shape(context, module, enum_shape, intrinsic)?;
            Ok((Vec::new(), size, align))
        }
    }
}

pub(crate) fn intrinsic_struct_shape(
    context: &LoweringContext,
    module: &mir::Module,
    enum_shape: &dyn Fn(mir::EnumId) -> StorageResult<(u64, u64)>,
    representation: &mir::IntrinsicStructRepresentation,
) -> StorageResult<(u64, u64)> {
    let layout = match representation {
        mir::IntrinsicStructRepresentation::MaybeUninit { value } => {
            return size_align(context, module, enum_shape, value);
        }
        mir::IntrinsicStructRepresentation::Unit => return Ok((0, 1)),
        mir::IntrinsicStructRepresentation::Integer(kind) => {
            context.integer_layout(integer_kind(*kind))
        }
        mir::IntrinsicStructRepresentation::Float(kind) => context.float_layout(*kind),
        mir::IntrinsicStructRepresentation::Char => {
            context.scalar_layout(lir::BackendScalarKind::I32)
        }
        mir::IntrinsicStructRepresentation::Boolean => {
            context.scalar_layout(lir::BackendScalarKind::I1)
        }
        mir::IntrinsicStructRepresentation::Ptr { .. } => {
            context.pointer_layout(lir::PointerKind::Raw)
        }
        mir::IntrinsicStructRepresentation::FunPtr { .. }
        | mir::IntrinsicStructRepresentation::GcLeafFunPtr { .. } => {
            context.pointer_layout(lir::PointerKind::Code)
        }
    };
    Ok((layout.size, layout.align))
}

pub(crate) fn declared_struct_shape(
    context: &LoweringContext,
    module: &mir::Module,
    enum_shape: &dyn Fn(mir::EnumId) -> StorageResult<(u64, u64)>,
    declared: &mir::DeclaredStruct,
) -> StorageResult<(Vec<lir::FieldLayout>, u64, u64)> {
    let shape = declared_struct_geometry(context, module, enum_shape, declared)?;
    Ok((
        shape
            .fields
            .into_iter()
            .map(lir::FieldLayout::from)
            .collect(),
        shape.storage.size(),
        shape.storage.alignment().get(),
    ))
}

pub(crate) fn declared_struct_geometry(
    context: &LoweringContext,
    module: &mir::Module,
    enum_shape: &dyn Fn(mir::EnumId) -> StorageResult<(u64, u64)>,
    declared: &mir::DeclaredStruct,
) -> StorageResult<lir::DeclaredStructGeometry> {
    let mir::DeclaredStruct {
        c_layout, fields, ..
    } = declared;
    if c_layout.is_some() && fields.is_empty() {
        return Err(lir::StorageReplayError::EmptyCLayout.into());
    }
    let policy = c_layout.map_or(lir::StoragePlacementPolicyV1::Ordinary, |contract| {
        lir::StoragePlacementPolicyV1::CLayout(lower_c_layout(contract))
    });
    let fields = fields
        .iter()
        .map(|field| {
            let (size, align) = size_align(context, module, enum_shape, &field.ty)?;
            Ok(lir::StorageGeometryV1::new(
                context.target_profile().data_layout(),
                size,
                align,
            )?)
        })
        .collect::<StorageResult<Vec<_>>>()?;
    Ok(lir::DeclaredStructGeometry::new(
        context.target_profile().data_layout(),
        policy,
        &fields,
    )?)
}

/// Size and alignment of a value of type `ty`. `String` and the M6
/// reference types are pointers (pointer-sized); aggregates recurse;
/// enums take their representation's shape.
pub(crate) fn size_align(
    context: &LoweringContext,
    module: &mir::Module,
    enum_shape: &dyn Fn(mir::EnumId) -> StorageResult<(u64, u64)>,
    ty: &mir::Type,
) -> StorageResult<(u64, u64)> {
    let (size, align) = match ty {
        mir::Type::Context(storage) => {
            let layout = context.pointer_layout(lir::PointerKind::Managed);
            (
                layout.size
                    * if storage.role == mir::ContextStorageRole::Mark {
                        2
                    } else {
                        1
                    },
                layout.align,
            )
        }
        mir::Type::Unit => (0, 1),
        mir::Type::Interface(_) => context.interface_layout(),
        mir::Type::Integer(kind) => {
            let layout = context.integer_layout(integer_kind(*kind));
            (layout.size, layout.align)
        }
        mir::Type::MachineScalar(_) => {
            let layout = context.machine_scalar_layout();
            (layout.size, layout.align)
        }
        mir::Type::Boolean => {
            let layout = context.scalar_layout(lir::BackendScalarKind::I1);
            (layout.size, layout.align)
        }
        mir::Type::String | mir::Type::Class(_) | mir::Type::Function(_) | mir::Type::Any => {
            let layout = context.pointer_layout(lir::PointerKind::Managed);
            (layout.size, layout.align)
        }
        mir::Type::Ptr(_) => {
            let layout = context.pointer_layout(lir::PointerKind::Raw);
            (layout.size, layout.align)
        }
        mir::Type::FunPtr(_) | mir::Type::GcLeafFunPtr(_) => {
            let layout = context.pointer_layout(lir::PointerKind::Code);
            (layout.size, layout.align)
        }
        mir::Type::Struct(id) => {
            let (_, size, align) = struct_shape(context, module, enum_shape, &module.structs[*id])?;
            (size, align)
        }
        mir::Type::Tuple(elements) => {
            let (_, size, align) = aggregate_shape(context, module, enum_shape, elements)?;
            (size, align)
        }
        mir::Type::Enum(id, _) => enum_shape(*id)?,
    };
    let geometry =
        lir::StorageGeometryV1::new(context.target_profile().data_layout(), size, align)?;
    Ok((geometry.size(), geometry.alignment().get()))
}
