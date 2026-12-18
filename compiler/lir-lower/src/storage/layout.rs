use super::*;

pub(crate) fn lir_size_align(
    context: &LoweringContext,
    ty: &lir::LirType,
    structs: &lir::StructDefs,
    enums: &lir::EnumDefs,
) -> StorageResult<(u64, u64)> {
    let target = context.target_profile();
    let special = match ty {
        lir::LirType::Void => return Ok((0, 1)),
        lir::LirType::MachineScalar(_) => context.machine_scalar_layout(),
        lir::LirType::ExceptionRecord => context.exception_record_layout(),
        _ => {
            let geometry = target.native_geometry(ty, structs, enums)?;
            return Ok((geometry.size(), geometry.alignment().get()));
        }
    };
    Ok((special.size, special.align))
}
