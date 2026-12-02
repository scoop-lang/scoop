use super::*;

impl<'ctx> FnEmitter<'_, 'ctx> {
    pub(super) fn emit_array_access(
        &mut self,
        instruction: &Instruction,
    ) -> Result<(), CodegenError> {
        let context = self.context;
        let builder = self.builder;
        let function = self.function;
        match instruction {
            Instruction::ArrayLen { out, operand, .. } => {
                if function.temps[*out].ty != LirType::I64
                    || function.value_ty(self.globals_arena, *operand) != scoop_lir::MANAGED_PTR
                {
                    return Err(CodegenError::internal(format!(
                        "array_len @{} requires ptr<managed> -> i64",
                        function.symbol()
                    )));
                }
                let array = self.value(*operand)?.into_pointer_value();
                let size_ptr = self.byte_gep(array, 16, "size_ptr")?;
                let name = format!("t{}", out.into_raw().into_u32());
                let size = builder
                    .build_load(context.i64_type(), size_ptr, &name)
                    .map_err(|e| {
                        CodegenError::backend(
                            format!("array_len @{symbol}: {e}", symbol = function.symbol()),
                            e,
                        )
                    })?;
                self.temps.insert(*out, size);
            }
            Instruction::ArrayGet {
                out,
                array,
                index,
                array_type,
            } => {
                let (array_metadata, _) = self.array_type(*array_type);
                let layout = array_metadata.layout.clone();
                let actual_out = &function.temps[*out].ty;
                let array_ty = function.value_ty(self.globals_arena, *array);
                let index_ty = function.value_ty(self.globals_arena, *index);
                if actual_out != &array_metadata.element
                    || array_ty != scoop_lir::MANAGED_PTR
                    || index_ty != LirType::I64
                {
                    return Err(CodegenError::internal(format!(
                        "array_get @{} requires ptr<managed>[i64] -> {}, got {}[{}] -> {}",
                        function.symbol(),
                        array_metadata.element.dump(),
                        array_ty.dump(),
                        index_ty.dump(),
                        actual_out.dump()
                    )));
                }
                let element_ty = basic_ty(
                    context,
                    self.structs,
                    self.enums,
                    self.managed_address_space,
                    &array_metadata.element,
                )?;
                let array = self.value(*array)?.into_pointer_value();
                let index = self.value(*index)?.into_int_value();
                if matches!(
                    layout.storage().kind(),
                    scoop_lir::ArrayElementStorageKindV1::ZeroSized { .. }
                ) {
                    self.temps.insert(*out, element_ty.const_zero());
                    return Ok(());
                }
                let element_ptr = self.element_ptr(array, &layout, index, "element_ptr")?;
                let name = format!("t{}", out.into_raw().into_u32());
                let value = builder
                    .build_load(element_ty, element_ptr, &name)
                    .map_err(|e| {
                        CodegenError::backend(
                            format!("array_get @{symbol}: {e}", symbol = function.symbol()),
                            e,
                        )
                    })?;
                self.temps.insert(*out, value);
            }
            Instruction::ArraySet {
                array,
                index,
                value,
                array_type,
                field,
            } => {
                let (array_metadata, _) = self.array_type(*array_type);
                let layout = array_metadata.layout.clone();
                let (expected, placement) = if let Some(index) = *field {
                    let LirType::Struct(id) = array_metadata.element else {
                        return Err(CodegenError::internal(
                            "array field store requires a struct".into(),
                        ));
                    };
                    let definition = &self.structs[id];
                    let geometry = definition
                        .field_storage_type(index as usize)
                        .zip(definition.field_layout(index as usize))
                        .ok_or_else(|| {
                            CodegenError::internal("unknown array element field".into())
                        })?;
                    (geometry.0, Some(geometry.1))
                } else {
                    (array_metadata.element.clone(), None)
                };
                let array_ty = function.value_ty(self.globals_arena, *array);
                let index_ty = function.value_ty(self.globals_arena, *index);
                let value_ty = function.value_ty(self.globals_arena, *value);
                if array_ty != scoop_lir::MANAGED_PTR
                    || index_ty != LirType::I64
                    || value_ty != expected
                {
                    return Err(CodegenError::internal(format!(
                        "array_set @{} requires ptr<managed>[i64] = {}, got {}[{}] = {}",
                        function.symbol(),
                        expected.dump(),
                        array_ty.dump(),
                        index_ty.dump(),
                        value_ty.dump()
                    )));
                }
                let array = self.value(*array)?.into_pointer_value();
                let index = self.value(*index)?.into_int_value();
                let scoop_lir::ArrayElementStorageKindV1::Inline { stride, scan, .. } =
                    layout.storage().kind()
                else {
                    return Ok(());
                };
                let element_ptr = self.element_ptr(array, &layout, index, "element_ptr")?;
                if let Some(field) = placement {
                    let address = self.byte_gep(element_ptr, field.offset, "element_field")?;
                    let stored = builder
                        .build_store(address, self.value(*value)?)
                        .map_err(|e| CodegenError::backend(format!("array field store: {e}"), e))?;
                    stored
                        .set_alignment(field.access_align as u32)
                        .map_err(|e| {
                            CodegenError::internal(format!("array field alignment: {e}"))
                        })?;
                    return self.heap_value_barrier(address, &expected);
                }
                self.heap_array_element_store(
                    array,
                    element_ptr,
                    self.value(*value)?,
                    stride.get(),
                    scan.as_ref_scan(),
                )?;
            }
            _ => unreachable!("array instruction dispatch is exhaustive"),
        }
        Ok(())
    }
}
