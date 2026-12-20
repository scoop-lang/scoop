use super::*;

mod c_layout;
mod enum_constants;
mod maybe_uninit;

pub(crate) use c_layout::{c_field_size, c_payload_fields, c_physical_field_index};

/// The LLVM type of a (non-void) LIR type: aggregates are literal
/// structs per the layout in LIR meta; Unit is the empty struct `{}`;
/// enums follow their fixed representation (spec 7.4).
pub(crate) fn basic_ty<'ctx>(
    context: &'ctx Context,
    structs: &StructDefs,
    enums: &EnumDefs,
    managed_address_space: ManagedAddressSpace,
    ty: &LirType,
) -> Result<BasicTypeEnum<'ctx>, CodegenError> {
    Ok(match ty {
        LirType::EngineRef(_) | LirType::WasmRecord(_) => {
            return Err(CodegenError::internal(
                "engine-managed LIR reached native emission".into(),
            ));
        }
        LirType::Void => {
            return Err(CodegenError::internal(
                "void is not a value type (locals, temps, call args)".to_string(),
            ));
        }
        LirType::I1 => context.bool_type().into(),
        LirType::I8 => context.i8_type().into(),
        LirType::I16 => context.i16_type().into(),
        LirType::I32 => context.i32_type().into(),
        LirType::I64 => context.i64_type().into(),
        LirType::F32 => context.f32_type().into(),
        LirType::F64 => context.f64_type().into(),
        // Machine scalar domains remain distinct in LIR and converge only at
        // this final physical lowering boundary.
        LirType::MachineScalar(_) => context.i64_type().into(),
        LirType::Ptr(kind) => pointer_ty(context, managed_address_space, *kind).into(),
        LirType::Interface => context
            .struct_type(
                &[
                    pointer_ty(context, managed_address_space, PointerKind::Managed).into(),
                    pointer_ty(context, managed_address_space, PointerKind::Metadata).into(),
                ],
                false,
            )
            .into(),
        LirType::ExceptionRecord => context
            .struct_type(
                &[
                    context.ptr_type(AddressSpace::default()).into(),
                    context.i32_type().into(),
                ],
                false,
            )
            .into(),
        LirType::Aggregate(elements) => {
            let fields: Vec<BasicTypeEnum> = elements
                .iter()
                .map(|element| basic_ty(context, structs, enums, managed_address_space, element))
                .collect::<Result<_, _>>()?;
            context.struct_type(&fields, false).into()
        }
        LirType::Struct(id) => {
            struct_ty(context, structs, enums, managed_address_space, *id)?.into()
        }
        LirType::Enum(id) => match &enums[*id].repr {
            EnumRepr::Integral { kind, .. } => basic_ty(
                context,
                structs,
                enums,
                managed_address_space,
                &kind.scalar_type(),
            )?,
            // Niche optimization: the value is a bare pointer.
            EnumRepr::Niche { kind, .. } => basic_ty(
                context,
                structs,
                enums,
                managed_address_space,
                &kind.storage_type(),
            )?,
            EnumRepr::Tagged {
                tag, size, align, ..
            } => tagged_ty(
                context,
                managed_address_space,
                *tag,
                *size,
                *align,
                &enums[*id].scan,
            )?
            .into(),
        },
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn llvm_constant<'ctx>(
    context: &'ctx Context,
    structs: &StructDefs,
    enums: &EnumDefs,
    globals: &BTreeMap<scoop_lir::GlobalId, GlobalValue<'ctx>>,
    managed_address_space: ManagedAddressSpace,
    target_data: &inkwell::targets::TargetData,
    expected_lir_ty: &LirType,
    value: &LirConstantImage,
) -> Result<BasicValueEnum<'ctx>, CodegenError> {
    let ty = basic_ty(
        context,
        structs,
        enums,
        managed_address_space,
        expected_lir_ty,
    )?;
    Ok(match value {
        LirConstantImage::Aggregate(elements) => {
            let LirType::Aggregate(types) = expected_lir_ty else {
                return Err(CodegenError::internal(
                    "tuple constant does not match its storage type".into(),
                ));
            };
            if elements.len() != types.len() {
                return Err(CodegenError::internal(
                    "tuple constant has the wrong element count".into(),
                ));
            }
            let values = elements
                .iter()
                .zip(types)
                .map(|(element, ty)| {
                    llvm_constant(
                        context,
                        structs,
                        enums,
                        globals,
                        managed_address_space,
                        target_data,
                        ty,
                        element,
                    )
                })
                .collect::<Result<Vec<_>, _>>()?;
            ty.into_struct_type().const_named_struct(&values).into()
        }
        LirConstantImage::Integer(value) => {
            if expected_lir_ty != &value.scalar_type() {
                return Err(CodegenError::internal(format!(
                    "{} constant does not match storage type {}",
                    value.kind().canonical_name(),
                    expected_lir_ty.dump(),
                )));
            }
            integer_ty(context, value.kind().width())
                .const_int(value.raw_bits(), false)
                .into()
        }
        LirConstantImage::Float(value) => float_constant(context, *value).into(),
        LirConstantImage::Bool(value) => {
            if expected_lir_ty != &LirType::I1 {
                return Err(CodegenError::internal(format!(
                    "Boolean constant does not match storage type {}",
                    expected_lir_ty.dump(),
                )));
            }
            context
                .bool_type()
                .const_int(u64::from(*value), false)
                .into()
        }
        LirConstantImage::NullPointer(kind) => {
            if expected_lir_ty != &LirType::Ptr(*kind) {
                return Err(CodegenError::internal(format!(
                    "{} null constant does not match storage type {}",
                    kind.dump(),
                    expected_lir_ty.dump(),
                )));
            }
            ty.into_pointer_type().const_null().into()
        }
        LirConstantImage::GlobalPointer { global, kind } => {
            if expected_lir_ty != &LirType::Ptr(*kind) {
                return Err(CodegenError::internal(format!(
                    "{} global pointer constant does not match storage type {}",
                    kind.dump(),
                    expected_lir_ty.dump(),
                )));
            }
            let expected = pointer_ty(context, managed_address_space, *kind);
            if ty.into_pointer_type() != expected {
                return Err(CodegenError::internal(
                    "global pointer constant does not match its storage type".to_string(),
                ));
            }
            let pointer = globals
                .get(global)
                .ok_or_else(|| {
                    CodegenError::internal(format!(
                        "global constant references unavailable global {}",
                        global.into_raw().into_u32()
                    ))
                })?
                .as_pointer_value();
            if pointer.get_type() != expected {
                return Err(CodegenError::internal(
                    "referenced global does not have the declared pointer provenance".to_string(),
                ));
            }
            pointer.into()
        }
        LirConstantImage::Enum { variant, fields } => enum_constants::enum_constant(
            context,
            structs,
            enums,
            globals,
            managed_address_space,
            target_data,
            expected_lir_ty,
            *variant,
            fields,
        )?,
        LirConstantImage::Struct { struct_id, fields } => {
            if expected_lir_ty != &LirType::Struct(*struct_id) {
                return Err(CodegenError::internal(format!(
                    "struct constant for s{} does not match storage type {}",
                    struct_id.into_raw(),
                    expected_lir_ty.dump(),
                )));
            }
            let definition = &structs[*struct_id];
            if fields.len() != definition.field_count() {
                return Err(CodegenError::internal(format!(
                    "global constant for `{}` has the wrong field count",
                    definition.name
                )));
            }
            let struct_type = ty.into_struct_type();
            match &definition.representation {
                StructRepresentation::Scoop {
                    fields: field_defs,
                    order,
                } => {
                    let values = order
                        .physical_fields(field_defs)
                        .map(|(index, field)| {
                            llvm_constant(
                                context,
                                structs,
                                enums,
                                globals,
                                managed_address_space,
                                target_data,
                                &field.ty,
                                &fields[index],
                            )
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    struct_type.const_named_struct(&values).into()
                }
                StructRepresentation::C {
                    fields: field_defs,
                    contract,
                } => {
                    let payload_types = c_payload_fields(
                        context,
                        structs,
                        enums,
                        managed_address_space,
                        scoop_lir::CStructView {
                            definition,
                            contract: *contract,
                            fields: field_defs,
                        },
                    )?;
                    let mut payload_values = Vec::with_capacity(payload_types.len());
                    let mut cursor = 0u64;
                    for (field, value) in field_defs.iter().zip(fields) {
                        if field.layout.offset > cursor {
                            let ty = payload_types[payload_values.len()];
                            payload_values.push(ty.const_zero());
                        }
                        let storage_type = field.ty.storage_type();
                        payload_values.push(llvm_constant(
                            context,
                            structs,
                            enums,
                            globals,
                            managed_address_space,
                            target_data,
                            &storage_type,
                            value,
                        )?);
                        cursor = field.layout.offset + c_field_size(structs, enums, &storage_type)?;
                    }
                    if payload_values.len() < payload_types.len() {
                        payload_values.push(payload_types[payload_values.len()].const_zero());
                    }
                    let payload_ty = context.struct_type(&payload_types, true);
                    let payload = payload_ty.const_named_struct(&payload_values);
                    let anchor = struct_type
                        .get_field_type_at_index(0)
                        .expect("C layout has an alignment anchor")
                        .const_zero();
                    struct_type
                        .const_named_struct(&[anchor, payload.into()])
                        .into()
                }
                StructRepresentation::Intrinsic(representation) => {
                    return Err(CodegenError::internal(format!(
                        "compiler intrinsic declaration shell `{}` ({representation:?}) cannot be emitted as an aggregate constant",
                        definition.name
                    )));
                }
            }
        }
    })
}

pub(crate) fn alignment_anchor<'ctx>(
    context: &'ctx Context,
    align: u64,
) -> Result<BasicTypeEnum<'ctx>, CodegenError> {
    let element: BasicTypeEnum = match align {
        1 => context.i8_type().into(),
        2 => context.i16_type().into(),
        4 => context.i32_type().into(),
        8 => context.i64_type().into(),
        16 => context.i64_type().vec_type(2).into(),
        _ => {
            return Err(CodegenError::internal(format!(
                "unsupported aggregate alignment {align}"
            )));
        }
    };
    Ok(element.array_type(0).into())
}

pub(crate) fn integer_ty(context: &Context, width: IntegerWidth) -> inkwell::types::IntType<'_> {
    match width {
        IntegerWidth::W8 => context.i8_type(),
        IntegerWidth::W16 => context.i16_type(),
        IntegerWidth::W32 => context.i32_type(),
        IntegerWidth::W64 => context.i64_type(),
    }
}

/// Tuple/interface indices are positional. C-layout payloads use their own
/// explicit-padding mapping, handled before this natural aggregate path.
pub(crate) fn natural_field_index(structs: &StructDefs, ty: &LirType, declared: u32) -> u32 {
    if let LirType::Struct(id) = ty
        && let StructRepresentation::Scoop { order, .. } = &structs[*id].representation
    {
        return order.physical_index(declared as usize) as u32;
    }
    declared
}

pub(crate) fn struct_ty<'ctx>(
    context: &'ctx Context,
    structs: &StructDefs,
    enums: &EnumDefs,
    managed_address_space: ManagedAddressSpace,
    id: scoop_lir::StructDefId,
) -> Result<StructType<'ctx>, CodegenError> {
    let definition = &structs[id];
    match &definition.representation {
        StructRepresentation::Intrinsic(scoop_lir::IntrinsicTypeRepresentation::MaybeUninit {
            scan,
            ..
        }) => maybe_uninit::storage_type(
            context,
            managed_address_space,
            definition.size,
            definition.align,
            scan,
        ),
        StructRepresentation::Scoop { fields, order } => {
            let fields = order
                .physical_fields(fields)
                .map(|(_, field)| {
                    basic_ty(context, structs, enums, managed_address_space, &field.ty)
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(context.struct_type(&fields, false))
        }
        StructRepresentation::Intrinsic(representation) => Err(CodegenError::internal(format!(
            "compiler intrinsic declaration shell `{}` ({representation:?}) cannot be emitted as an aggregate struct",
            definition.name
        ))),
        StructRepresentation::C { contract, fields } => {
            let layout = scoop_lir::CStructView {
                definition,
                contract: *contract,
                fields,
            };
            let anchor = alignment_anchor(context, definition.align)?;
            let payload = context.struct_type(
                &c_payload_fields(context, structs, enums, managed_address_space, layout)?,
                true,
            );
            Ok(context.struct_type(&[anchor, payload.into()], false))
        }
    }
}

/// Physical storage for a tagged enum. Non-reference payload remains opaque,
/// but every fixed GC slot is an AS1 pointer field so SROA cannot turn a
/// managed reference into integer/byte fragments.
pub(crate) fn tagged_ty<'ctx>(
    context: &'ctx Context,
    managed_address_space: ManagedAddressSpace,
    tag: IntegerWidth,
    size: u64,
    align: u64,
    scan: &RefScan,
) -> Result<inkwell::types::StructType<'ctx>, CodegenError> {
    if size < tag.bytes()
        || align < tag.bytes()
        || !align.is_power_of_two()
        || !size.is_multiple_of(align)
    {
        return Err(CodegenError::internal(format!(
            "invalid tagged enum size/alignment {size}/{align}"
        )));
    }
    let mut references = Vec::new();
    flatten_ref_scan(scan, &mut references);
    if references.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(CodegenError::internal(
            "tagged enum reference offsets are not strictly ordered".to_string(),
        ));
    }

    let mut fields: Vec<BasicTypeEnum> = vec![integer_ty(context, tag).into()];
    let mut cursor = tag.bytes();
    for offset in references {
        let end = offset
            .checked_add(managed_address_space.layout.size_bytes())
            .ok_or_else(|| {
                CodegenError::internal("tagged enum reference offset overflows u64".to_string())
            })?;
        if offset < cursor
            || offset % managed_address_space.layout.alignment_bytes() != 0
            || end > size
        {
            return Err(CodegenError::internal(format!(
                "invalid tagged enum reference slot [{offset}, {end}) for size {size}"
            )));
        }
        push_raw_storage(context, &mut fields, offset - cursor, align)?;
        fields.push(managed_ptr_ty(context, managed_address_space).into());
        cursor = end;
    }
    push_raw_storage(context, &mut fields, size - cursor, align)?;
    if align > 8 {
        fields.push(alignment_anchor(context, align)?);
    }
    Ok(context.struct_type(&fields, false))
}

pub(crate) fn flatten_ref_scan(scan: &RefScan, offsets: &mut Vec<u64>) {
    match scan {
        RefScan::None => {}
        RefScan::References(references) => offsets.extend(references),
        RefScan::Sequence(parts) => {
            for part in parts {
                flatten_ref_scan(part, offsets);
            }
        }
        RefScan::Array { .. } => {
            unreachable!("inline value scans cannot contain variable object scans")
        }
    }
}

fn push_raw_storage<'ctx>(
    context: &'ctx Context,
    fields: &mut Vec<BasicTypeEnum<'ctx>>,
    bytes: u64,
    align: u64,
) -> Result<(), CodegenError> {
    let width = align.min(8);
    let words = u32::try_from(bytes / width).map_err(|cause| {
        CodegenError::internal_cause("raw storage exceeds u32::MAX cells".into(), cause)
    })?;
    if words != 0 {
        // Integer cells preserve every bit without payload validity assumptions.
        // Byte arrays otherwise make SROA expose byte assembly to vectorization.
        let cell = match width {
            1 => context.i8_type(),
            2 => context.i16_type(),
            4 => context.i32_type(),
            _ => context.i64_type(),
        };
        fields.push(cell.array_type(words).into());
    }
    let tail = (bytes % width) as u32;
    if tail != 0 {
        fields.push(context.i8_type().array_type(tail).into());
    }
    Ok(())
}

pub(crate) fn arena_index<T>(id: Idx<T>) -> usize {
    id.into_raw().into_u32() as usize
}

/// Native/code/metadata pointer type.
pub(crate) fn ptr_ty(context: &Context) -> inkwell::types::PointerType<'_> {
    context.ptr_type(AddressSpace::default())
}

/// Moving-GC object-start pointer type. Address space 1 is part of the fixed
/// LLVM 22.1 backend contract and is the only address space RS4GC traces.
pub(crate) fn managed_ptr_ty(
    context: &Context,
    managed_address_space: ManagedAddressSpace,
) -> inkwell::types::PointerType<'_> {
    context.ptr_type(managed_address_space.inkwell())
}

pub(crate) fn pointer_ty(
    context: &Context,
    managed_address_space: ManagedAddressSpace,
    kind: scoop_lir::PointerKind,
) -> inkwell::types::PointerType<'_> {
    match kind {
        scoop_lir::PointerKind::Managed => managed_ptr_ty(context, managed_address_space),
        scoop_lir::PointerKind::Raw
        | scoop_lir::PointerKind::Code
        | scoop_lir::PointerKind::Metadata => ptr_ty(context),
    }
}
