//! Storage projection for ordinary byte accesses and native roots.

use scoop_lir as lir;
use std::collections::HashSet;

use crate::{LoweringContext, StorageLoweringError, StorageResult, metadata::sequence};

mod layout;
mod native;

pub(crate) use layout::lir_size_align;
pub(crate) use native::native_scan;

#[cfg(test)]
mod tests;

pub(crate) fn bytes(
    context: &LoweringContext,
    ty: lir::LirType,
    structs: &lir::StructDefs,
    enums: &lir::EnumDefs,
) -> StorageResult<lir::StorageLayout> {
    let (size, alignment) = lir_size_align(context, &ty, structs, enums)?;
    bind_bytes(ty, size, alignment)
}

pub(crate) fn bind_bytes(
    ty: lir::LirType,
    size: u64,
    alignment: u64,
) -> StorageResult<lir::StorageLayout> {
    if size == 0 {
        let layout = lir::ZeroSizedLayout::new(alignment)?;
        return Ok(lir::StorageLayout::ZeroSized(lir::ZeroSizedValue::new(
            ty, layout,
        )?));
    }
    let layout = lir::NonZeroLayout::new(size, alignment)?;
    Ok(lir::StorageLayout::NonZero(lir::ByteValue::new(
        ty, layout,
    )?))
}

pub(crate) fn native(
    context: &LoweringContext,
    ty: lir::LirType,
    structs: &lir::StructDefs,
    enums: &lir::EnumDefs,
) -> StorageResult<lir::StorageLayout<lir::NativeValue>> {
    Ok(match bytes(context, ty, structs, enums)? {
        lir::StorageLayout::ZeroSized(value) => {
            native::scan_at(
                context,
                value.storage_type(),
                structs,
                enums,
                (0, value.layout().alignment().get()),
                0,
                &mut HashSet::new(),
            )?;
            lir::StorageLayout::ZeroSized(value)
        }
        lir::StorageLayout::NonZero(value) => {
            let layout = value.layout();
            let scan = native::scan_at(
                context,
                value.storage_type(),
                structs,
                enums,
                (layout.size().get(), layout.alignment().get()),
                0,
                &mut HashSet::new(),
            )?;
            lir::StorageLayout::NonZero(lir::NativeValue::from_bytes(value, scan))
        }
    })
}

pub(crate) fn native_global(
    context: &LoweringContext,
    ty: &lir::LirType,
    structs: &lir::StructDefs,
    enums: &lir::EnumDefs,
) -> StorageResult<(lir::StorageGeometryV1, lir::RefScan)> {
    let geometry = context
        .target_profile()
        .native_geometry(ty, structs, enums)?;
    let scan = native::scan_at(
        context,
        ty,
        structs,
        enums,
        (geometry.size(), geometry.alignment().get()),
        0,
        &mut HashSet::new(),
    )?;
    Ok((geometry, scan))
}
