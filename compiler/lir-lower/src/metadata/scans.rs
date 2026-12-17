use super::*;

/// Normalize through the shared runtime scan implementation before emission.
pub(crate) fn sequence(
    parts: impl IntoIterator<Item = lir::RefScan>,
) -> StorageResult<lir::RefScan> {
    Ok(
        lir::CheckedRefScanV1::normalize(lir::RefScan::Sequence(parts.into_iter().collect()))?
            .into_ref_scan(),
    )
}

pub(super) type EnumLookup<'a> =
    dyn Fn(mir::EnumId) -> StorageResult<(&'a lir::EnumRepr, &'a lir::RefScan)> + 'a;

fn completed(
    enums: &lir::EnumDefs,
    id: mir::EnumId,
) -> StorageResult<(&lir::EnumRepr, &lir::RefScan)> {
    let def = &enums[enum_def_id(id)];
    Ok((&def.repr, &def.scan))
}

/// Scan program for `fields` laid out at `offsets`, shifted by `base`.
pub(crate) fn scan_fields(
    context: &LoweringContext,
    module: &mir::Module,
    enums: &lir::EnumDefs,
    fields: &[mir::Type],
    offsets: &[u64],
    base: u64,
) -> StorageResult<lir::RefScan> {
    nested_fields(
        context,
        module,
        &|id| completed(enums, id),
        fields,
        offsets,
        base,
    )
}

fn nested_fields(
    context: &LoweringContext,
    module: &mir::Module,
    lookup: &EnumLookup<'_>,
    fields: &[mir::Type],
    offsets: &[u64],
    base: u64,
) -> StorageResult<lir::RefScan> {
    if fields.len() != offsets.len() {
        return Err(StorageLoweringError::InvalidRepresentation(
            "field and offset counts differ",
        ));
    }
    let scans = fields
        .iter()
        .zip(offsets)
        .map(|(field, offset)| {
            let offset = base
                .checked_add(*offset)
                .ok_or(lir::RefScanValidationError::OffsetOverflow)?;
            field_ref_scan(context, module, lookup, field, offset)
        })
        .collect::<StorageResult<Vec<_>>>()?;
    sequence(scans)
}

/// Recursive scan program for one inline value at `base`.
pub(crate) fn ref_scan(
    context: &LoweringContext,
    module: &mir::Module,
    enums: &lir::EnumDefs,
    ty: &mir::Type,
    base: u64,
) -> StorageResult<lir::RefScan> {
    field_ref_scan(context, module, &|id| completed(enums, id), ty, base)
}

pub(super) fn field_ref_scan(
    context: &LoweringContext,
    module: &mir::Module,
    lookup: &EnumLookup<'_>,
    ty: &mir::Type,
    base: u64,
) -> StorageResult<lir::RefScan> {
    let enum_shape = |id| Ok(repr_shape(context, lookup(id)?.0));
    Ok(match ty {
        mir::Type::Context(storage) => {
            if storage.role == mir::ContextStorageRole::Mark {
                lir::RefScan::References(vec![
                    base,
                    base + context.pointer_layout(lir::PointerKind::Managed).size,
                ])
            } else {
                lir::RefScan::References(vec![base])
            }
        }
        mir::Type::String
        | mir::Type::Class(_)
        | mir::Type::Interface(_)
        | mir::Type::Function(_)
        | mir::Type::Any => lir::RefScan::References(vec![base]),
        mir::Type::Struct(id) => match &module.structs[*id].representation {
            mir::StructRepresentation::Intrinsic(
                mir::IntrinsicStructRepresentation::Float(_)
                | mir::IntrinsicStructRepresentation::Char,
            ) => lir::RefScan::None,
            mir::StructRepresentation::Intrinsic(
                mir::IntrinsicStructRepresentation::MaybeUninit { value },
            ) => field_ref_scan(context, module, lookup, value, base)?,
            mir::StructRepresentation::Intrinsic(_) => {
                return Err(StorageLoweringError::InvalidRepresentation(
                    "intrinsic scalar requires its canonical value type",
                ));
            }
            mir::StructRepresentation::Declared(declared) => {
                let fields: Vec<_> = declared
                    .fields
                    .iter()
                    .map(|field| field.ty.clone())
                    .collect();
                let (layouts, _, _) =
                    declared_struct_shape(context, module, &enum_shape, declared)?;
                let offsets: Vec<_> = layouts.iter().map(|field| field.offset).collect();
                nested_fields(context, module, lookup, &fields, &offsets, base)?
            }
        },
        mir::Type::Tuple(fields) => {
            let (offsets, _, _) = aggregate_shape(context, module, &enum_shape, fields)?;
            nested_fields(context, module, lookup, fields, &offsets, base)?
        }
        mir::Type::Enum(id, _) => {
            let (_, scan) = lookup(*id)?;
            match scan {
                lir::RefScan::None => lir::RefScan::None,
                lir::RefScan::References(offsets) => lir::RefScan::References(
                    offsets
                        .iter()
                        .map(|offset| {
                            base.checked_add(*offset)
                                .ok_or(lir::RefScanValidationError::OffsetOverflow)
                        })
                        .collect::<Result<_, _>>()?,
                ),
                _ => {
                    return Err(StorageLoweringError::InvalidRepresentation(
                        "an inline enum requires fixed reference offsets",
                    ));
                }
            }
        }
        mir::Type::Unit
        | mir::Type::Integer(_)
        | mir::Type::MachineScalar(_)
        | mir::Type::Boolean
        | mir::Type::Ptr(_)
        | mir::Type::FunPtr(_)
        | mir::Type::GcLeafFunPtr(_) => lir::RefScan::None,
    })
}

/// Build inline storage only after the scan is proven against its complete
/// extent. In particular, zero-sized storage cannot silently discard roots.
pub(crate) fn value_storage(
    context: &LoweringContext,
    size: u64,
    alignment: u64,
    scan: lir::RefScan,
) -> StorageResult<lir::ValueStorageLayoutV1> {
    lir::StorageGeometryV1::new(context.target_profile().data_layout(), size, alignment)?;
    let scan = lir::CheckedRefScanV1::normalize(scan)?;
    Ok(if size == 0 {
        scan.validate_extent(context.target_profile(), size, alignment)?;
        lir::ValueStorageLayoutV1::zero_sized(alignment)?
    } else {
        lir::ValueStorageLayoutV1::inline_checked(context.target_profile(), size, alignment, scan)?
    })
}
