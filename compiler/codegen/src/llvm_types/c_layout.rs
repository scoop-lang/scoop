//! LLVM payloads for complete C-layout views.

use super::*;

use scoop_lir::{CType, LirTargetProfile};

pub(crate) fn c_field_size(structs: &StructDefs, profile: LirTargetProfile, ty: &CType) -> u64 {
    match ty {
        CType::Boolean => 1,
        CType::Integer(kind) | CType::IntegralEnum { kind, .. } => {
            profile.integer_layout(*kind).size_bytes()
        }
        CType::Float(kind) => profile.float_layout(*kind).size_bytes(),
        CType::DataPointer { .. } => profile.data_pointer().layout().size_bytes(),
        CType::CodePointer { .. } => profile.code_pointer().layout().size_bytes(),
        CType::Struct(reference) => structs[reference.definition()].size,
    }
}

pub(crate) fn c_payload_fields<'ctx>(
    context: &'ctx Context,
    structs: &StructDefs,
    enums: &EnumDefs,
    managed_address_space: ManagedAddressSpace,
    layout: scoop_lir::CStructView<'_>,
) -> Result<Vec<BasicTypeEnum<'ctx>>, CodegenError> {
    let mut physical = Vec::new();
    let mut cursor = 0u64;
    let definition = layout.definition;
    let fields = layout.fields;
    for field in fields {
        let padding = field.layout.offset.checked_sub(cursor).ok_or_else(|| {
            CodegenError::internal(format!(
                "overlapping fields in C layout `{}`",
                definition.name
            ))
        })?;
        if padding != 0 {
            physical.push(context.i8_type().array_type(padding as u32).into());
        }
        let storage_type = field.ty.storage_type();
        physical.push(basic_ty(
            context,
            structs,
            enums,
            managed_address_space,
            &storage_type,
        )?);
        cursor =
            field.layout.offset + c_field_size(structs, managed_address_space.profile, &field.ty);
    }
    let tail = definition.size.checked_sub(cursor).ok_or_else(|| {
        CodegenError::internal(format!("fields exceed C layout `{}`", definition.name))
    })?;
    if tail != 0 {
        physical.push(context.i8_type().array_type(tail as u32).into());
    }
    Ok(physical)
}

/// LLVM field index of a logical C-layout field inside the packed
/// payload struct. Explicit padding arrays occupy physical fields but
/// are deliberately absent from LIR's source-level field numbering.
pub(crate) fn c_physical_field_index(
    structs: &StructDefs,
    profile: LirTargetProfile,
    layout: scoop_lir::CStructView<'_>,
    logical_index: u32,
) -> Result<u32, CodegenError> {
    let mut physical_index = 0u32;
    let mut cursor = 0u64;
    let definition = layout.definition;
    let fields = layout.fields;
    for (index, field) in fields.iter().enumerate() {
        if field.layout.offset > cursor {
            physical_index += 1;
        }
        if index == logical_index as usize {
            return Ok(physical_index);
        }
        physical_index += 1;
        cursor = field.layout.offset + c_field_size(structs, profile, &field.ty);
    }
    Err(CodegenError::internal(format!(
        "field {logical_index} out of range for C layout `{}`",
        definition.name
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use scoop_lir::{
        CCodePointerStorage, CDataPointee, CDataPointerStorage, CFunctionType, CReturnType,
    };
    use scoop_target_data::{DARWIN_AARCH64, LINUX_ARMV7_GNU, WASM32_WASIP1};

    #[test]
    fn c_pointer_fields_use_target_width() {
        let structs = StructDefs::default();
        let data = CType::DataPointer {
            pointee: CDataPointee::OpaqueVoid,
            storage: CDataPointerStorage::Direct,
        };
        let code = CType::CodePointer {
            signature: Box::new(CFunctionType {
                params: vec![],
                return_type: CReturnType::Void,
            }),
            storage: CCodePointerStorage::Direct,
        };
        for (profile, size) in [
            (LINUX_ARMV7_GNU, 4),
            (WASM32_WASIP1, 4),
            (DARWIN_AARCH64, 8),
        ] {
            assert_eq!(c_field_size(&structs, profile, &data), size);
            assert_eq!(c_field_size(&structs, profile, &code), size);
        }
    }
}
