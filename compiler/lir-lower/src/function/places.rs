use super::*;

pub(super) fn source_local(
    context: &LoweringContext,
    module: &mir::Module,
    local: &mir::Local,
    address_taken: bool,
    structs: &lir::StructDefs,
    enums: &lir::EnumDefs,
) -> StorageResult<lir::Local> {
    let storage = match storage::native(context, lir_type(module, &local.ty), structs, enums)? {
        lir::StorageLayout::ZeroSized(representation) => {
            let value = lir::LogicalZstValue::new(
                exact_type_record(module, &local.ty).id(),
                representation,
            );
            if address_taken {
                lir::LocalStorage::AddressableZst(value)
            } else {
                lir::LocalStorage::LogicalZst(value)
            }
        }
        lir::StorageLayout::NonZero(value) => lir::LocalStorage::NonZero(value),
    };
    Ok(lir::Local::new(local.name.clone(), storage))
}
