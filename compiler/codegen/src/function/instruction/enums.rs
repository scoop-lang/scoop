use super::*;

mod integral;

impl<'ctx> FnEmitter<'_, 'ctx> {
    fn tagged_destination(&self, out: TempId) -> Result<Option<PointerValue<'ctx>>, CodegenError> {
        let instructions = &self.function.blocks[self.current_block].instructions;
        let next = self.current_instruction + 1;
        if self.debug.is_none()
            && next < instructions.len()
            && let Instruction::Store {
                local,
                value: Value::Temp(temp),
            } = instructions[next]
            && temp == out
            && self.function.locals[local].ty() == &self.function.temps[out].ty
            && matches!(
                self.function.locals[local].storage(),
                scoop_lir::LocalStorage::NonZero(_)
            )
        {
            return self.local_pointer(local).map(Some);
        }
        Ok(None)
    }

    // SysV copies wide byval arguments with a 16-byte load. Store that
    // prefix together so it can forward from one store, including the zero
    // padding above the little-endian tag. Never pack a managed reference.
    fn store_enum_prefix(
        &self,
        slot: PointerValue<'ctx>,
        variant: u32,
        value: BasicValueEnum<'ctx>,
    ) -> Result<(), CodegenError> {
        let word = self.context.i64_type();
        let error = |e| CodegenError::backend(format!("pack tagged prefix: {e}"), e);
        let bits = self
            .builder
            .build_bit_cast(value, word, "payload.bits")
            .map_err(error)?;
        let prefix = inkwell::types::VectorType::const_vector(&[
            word.const_int(variant.into(), false),
            word.const_zero(),
        ]);
        let packed = self
            .builder
            .build_insert_element(
                prefix,
                bits,
                self.context.i32_type().const_int(1, false),
                "enum.prefix",
            )
            .map_err(error)?;
        self.builder
            .build_store(slot, packed)
            .map_err(error)?
            .set_alignment(8)
            .map_err(|e| CodegenError::internal(format!("align tagged prefix: {e}")))?;
        Ok(())
    }

    fn tagged_operand_slot(
        &self,
        operand: Value,
        name: &str,
    ) -> Result<PointerValue<'ctx>, CodegenError> {
        if self.debug.is_none()
            && let Some(slot) = self.operand_stack_slot(operand)?
        {
            return Ok(slot);
        }
        let value = self.value(operand)?;
        let slot = self.entry_alloca(value.get_type(), name)?;
        self.builder
            .build_store(slot, value)
            .map_err(|error| CodegenError::backend(format!("spill {name}: {error}"), error))?;
        Ok(slot)
    }

    pub(super) fn emit_enum_instruction(
        &mut self,
        instruction: &Instruction,
    ) -> Result<(), CodegenError> {
        let context = self.context;
        let builder = self.builder;
        let function = self.function;
        match instruction {
            Instruction::EnumWrap {
                out,
                variant,
                fields,
            } => {
                let enum_id = variant.definition();
                let variant_index = variant.index();
                let def = &self.enums[enum_id];
                let name = format!("t{}", out.into_raw().into_u32());
                let result: BasicValueEnum = match &def.repr {
                    EnumRepr::Integral { kind, values } => basic_ty(
                        context,
                        self.structs,
                        self.enums,
                        self.managed_address_space,
                        &kind.scalar_type(),
                    )?
                    .into_int_type()
                    .const_int(values[variant_index as usize], false)
                    .into(),
                    EnumRepr::Niche {
                        payload_variant, ..
                    } => {
                        if variant_index == *payload_variant {
                            // The payload is the bare pointer itself.
                            self.value(fields[0])?
                        } else {
                            // The payload-less variant is the null pointer.
                            basic_ty(
                                context,
                                self.structs,
                                self.enums,
                                self.managed_address_space,
                                &function.temps[*out].ty,
                            )?
                            .const_zero()
                        }
                    }
                    EnumRepr::Tagged {
                        tag,
                        variants,
                        size,
                        align,
                    } => {
                        // The full value is zero before tag/payload writes,
                        // so every inactive ref-bearing slot is safe for
                        // unconditional GC scanning.
                        let ty = tagged_ty(
                            context,
                            self.managed_address_space,
                            *tag,
                            *size,
                            *align,
                            &def.scan,
                        )?;
                        // Consume all inputs before touching a destination that may
                        // itself supply a payload. There is no safepoint before Store.
                        let payload = fields
                            .iter()
                            .map(|value| self.value(*value))
                            .collect::<Result<Vec<_>, _>>()?;
                        let destination = self.tagged_destination(*out)?;
                        let slot = match destination {
                            Some(slot) => slot,
                            None => self.entry_alloca(ty.into(), "enum_wrap")?,
                        };
                        builder.build_store(slot, ty.const_zero()).map_err(|e| {
                            CodegenError::backend(
                                format!(
                                    "enum_wrap zero @{symbol}: {e}",
                                    symbol = function.symbol()
                                ),
                                e,
                            )
                        })?;
                        let variant_repr = &variants[variant_index as usize];
                        if destination.is_some()
                            && self.profile.optimization() == scoop_lir::OptimizationMode::Release
                            && self.profile.lir_target_profile().procedure_abi()
                                == scoop_lir::ProcedureAbi::SysvAmd64
                            && *size > 16
                            && *align >= 8
                            && variant_repr.gc_free
                            && let [field] = variant_repr.fields.as_slice()
                            && field.offset == 8
                            && matches!(field.ty, LirType::I64 | LirType::F64)
                        {
                            self.store_enum_prefix(slot, variant_index, payload[0])?;
                        } else {
                            let tag_ptr = self.tag_ptr(slot, ty)?;
                            let tag_value = crate::llvm_types::integer_ty(context, *tag)
                                .const_int(variant_index as u64, false);
                            builder.build_store(tag_ptr, tag_value).map_err(|e| {
                                CodegenError::backend(
                                    format!("enum_wrap tag @{}: {e}", function.symbol()),
                                    e,
                                )
                            })?;
                            for (value, field) in payload.into_iter().zip(&variant_repr.fields) {
                                let field_ptr =
                                    self.enum_field_ptr(slot, field.offset, "field_ptr")?;
                                builder.build_store(field_ptr, value).map_err(|e| {
                                    CodegenError::backend(
                                        format!("enum_wrap field @{}: {e}", function.symbol()),
                                        e,
                                    )
                                })?;
                            }
                        }
                        builder.build_load(ty, slot, &name).map_err(|e| {
                            CodegenError::backend(
                                format!("enum_wrap @{symbol}: {e}", symbol = function.symbol()),
                                e,
                            )
                        })?
                    }
                };
                self.temps.insert(*out, result);
            }
            Instruction::EnumTag {
                out,
                enum_id,
                operand,
            } => {
                if function.temps[*out].ty != LirType::MachineScalar(MachineScalarKind::EnumTag) {
                    return Err(CodegenError::internal(format!(
                        "enum_tag @{} must produce machine<enum-tag>",
                        function.symbol()
                    )));
                }
                let operand_ty = function.value_ty(self.globals_arena, *operand);
                if operand_ty != LirType::Enum(*enum_id) {
                    return Err(CodegenError::internal(format!(
                        "enum_tag @{} expects e{}, got {}",
                        function.symbol(),
                        enum_id.into_raw(),
                        operand_ty.dump()
                    )));
                }
                let def = &self.enums[*enum_id];
                let operand = self.value(*operand)?;
                let name = format!("t{}", out.into_raw().into_u32());
                let result: BasicValueEnum = match &def.repr {
                    EnumRepr::Integral { values, .. } => self
                        .integral_enum_tag(operand.into_int_value(), values, &name)?
                        .into(),
                    // Niche: the tag value is the variant index — null ↔
                    // the payload-less variant, non-null ↔ the payload
                    // variant.
                    EnumRepr::Niche {
                        kind,
                        payload_variant,
                    } => {
                        let operand = if *kind == scoop_lir::NullNicheKind::Interface {
                            builder
                                .build_extract_value(operand.into_struct_value(), 0, "niche_object")
                                .map_err(|e| {
                                    CodegenError::backend(format!("interface niche object: {e}"), e)
                                })?
                        } else {
                            operand
                        };
                        let operand = operand.into_pointer_value();
                        let non_null = builder
                            .build_int_compare(
                                IntPredicate::NE,
                                operand,
                                operand.get_type().const_null(),
                                "non_null",
                            )
                            .map_err(|e| {
                                CodegenError::backend(
                                    format!("enum_tag @{symbol}: {e}", symbol = function.symbol()),
                                    e,
                                )
                            })?;
                        let i64_ty = context.i64_type();
                        builder
                            .build_select(
                                non_null,
                                i64_ty.const_int(*payload_variant as u64, false),
                                i64_ty.const_int((1 - *payload_variant) as u64, false),
                                &name,
                            )
                            .map_err(|e| {
                                CodegenError::backend(
                                    format!("enum_tag @{symbol}: {e}", symbol = function.symbol()),
                                    e,
                                )
                            })?
                    }
                    EnumRepr::Tagged { .. } => {
                        let tag = builder
                            .build_extract_value(operand.into_struct_value(), 0, &name)
                            .map_err(|e| {
                                CodegenError::backend(
                                    format!("enum_tag @{}: {e}", function.symbol()),
                                    e,
                                )
                            })?
                            .into_int_value();
                        builder
                            .build_int_z_extend_or_bit_cast(tag, context.i64_type(), &name)
                            .map_err(|e| CodegenError::backend(format!("extend enum tag: {e}"), e))?
                            .into()
                    }
                };
                self.temps.insert(*out, result);
            }
            Instruction::EnumField {
                out,
                enum_id,
                variant,
                index,
                operand,
            } => {
                let def = &self.enums[*enum_id];
                let operand_ty = function.value_ty(self.globals_arena, *operand);
                if operand_ty != LirType::Enum(*enum_id) {
                    return Err(CodegenError::internal(format!(
                        "enum_field @{} expects e{}, got {}",
                        function.symbol(),
                        enum_id.into_raw(),
                        operand_ty.dump()
                    )));
                }
                let expected_ty = match &def.repr {
                    EnumRepr::Niche {
                        kind,
                        payload_variant,
                    } if variant == payload_variant && *index == 0 => {
                        let out_ty = &function.temps[*out].ty;
                        let expected = kind.storage_type();
                        if out_ty != &expected {
                            return Err(CodegenError::internal(format!(
                                "enum_field @{} niche payload produces {}, expected {}",
                                function.symbol(),
                                out_ty.dump(),
                                expected.dump(),
                            )));
                        }
                        None
                    }
                    EnumRepr::Niche { .. } | EnumRepr::Integral { .. } => {
                        return Err(CodegenError::internal(format!(
                            "enum_field @{} has an invalid variant or field index",
                            function.symbol()
                        )));
                    }
                    EnumRepr::Tagged { variants, .. } => {
                        let expected = variants
                            .get(*variant as usize)
                            .and_then(|variant| variant.fields.get(*index as usize))
                            .ok_or_else(|| {
                                CodegenError::internal(format!(
                                    "enum_field @{} has an invalid variant or field index",
                                    function.symbol()
                                ))
                            })?;
                        Some(&expected.ty)
                    }
                };
                if let Some(expected_ty) = expected_ty
                    && &function.temps[*out].ty != expected_ty
                {
                    return Err(CodegenError::internal(format!(
                        "enum_field @{} produces {}, expected {}",
                        function.symbol(),
                        function.temps[*out].ty.dump(),
                        expected_ty.dump()
                    )));
                }
                let name = format!("t{}", out.into_raw().into_u32());
                let result: BasicValueEnum = match &def.repr {
                    // Niche: the payload is the pointer itself; lir-lower
                    // only emits this on paths where the tag is known.
                    EnumRepr::Niche { .. } => self.value(*operand)?,
                    EnumRepr::Integral { .. } => {
                        return Err(CodegenError::internal(
                            "integral enum variants have no payload".into(),
                        ));
                    }
                    EnumRepr::Tagged { variants, .. } => {
                        let slot = self.tagged_operand_slot(*operand, "enum_field")?;
                        let variant_repr = &variants[*variant as usize];
                        let field = &variant_repr.fields[*index as usize];
                        let field_ptr = self.enum_field_ptr(slot, field.offset, "field_ptr")?;
                        let field_ty = basic_ty(
                            context,
                            self.structs,
                            self.enums,
                            self.managed_address_space,
                            &field.ty,
                        )?;
                        builder
                            .build_load(field_ty, field_ptr, &name)
                            .map_err(|e| {
                                CodegenError::backend(
                                    format!(
                                        "enum_field @{symbol}: {e}",
                                        symbol = function.symbol()
                                    ),
                                    e,
                                )
                            })?
                    }
                };
                self.temps.insert(*out, result);
            }
            Instruction::VariantTest {
                out,
                operand,
                variant,
            } => {
                if !self.enums.contains_variant(*variant) {
                    return Err(CodegenError::internal(format!(
                        "variant_test @{} carries a variant reference that is invalid for this module",
                        function.symbol()
                    )));
                }
                if function.temps[*out].ty != LirType::I1 {
                    return Err(CodegenError::internal(format!(
                        "variant_test @{} must produce i1",
                        function.symbol()
                    )));
                }
                let enum_id = variant.definition();
                let operand_ty = function.value_ty(self.globals_arena, *operand);
                if operand_ty != LirType::Enum(enum_id) {
                    return Err(CodegenError::internal(format!(
                        "variant_test @{} expects e{}, got {}",
                        function.symbol(),
                        enum_id.into_raw(),
                        operand_ty.dump()
                    )));
                }
                let def = &self.enums[enum_id];
                let operand = self.value(*operand)?;
                let name = format!("t{}", out.into_raw().into_u32());
                let result: BasicValueEnum = match &def.repr {
                    EnumRepr::Integral { values, .. } => builder
                        .build_int_compare(
                            IntPredicate::EQ,
                            operand.into_int_value(),
                            operand
                                .into_int_value()
                                .get_type()
                                .const_int(values[variant.index() as usize], false),
                            &name,
                        )
                        .map_err(|error| {
                            CodegenError::backend(format!("integral variant test: {error}"), error)
                        })?
                        .into(),
                    EnumRepr::Niche {
                        kind,
                        payload_variant,
                    } => {
                        let operand = if *kind == scoop_lir::NullNicheKind::Interface {
                            builder
                                .build_extract_value(operand.into_struct_value(), 0, "niche_object")
                                .map_err(|e| {
                                    CodegenError::backend(format!("interface niche object: {e}"), e)
                                })?
                        } else {
                            operand
                        };
                        let pointer = operand.into_pointer_value();
                        let predicate = if variant.index() == *payload_variant {
                            IntPredicate::NE
                        } else {
                            IntPredicate::EQ
                        };
                        builder
                            .build_int_compare(
                                predicate,
                                pointer,
                                pointer.get_type().const_null(),
                                &name,
                            )
                            .map_err(|error| {
                                CodegenError::backend(
                                    format!(
                                        "variant_test @{symbol}: {error}",
                                        symbol = function.symbol()
                                    ),
                                    error,
                                )
                            })?
                            .into()
                    }
                    EnumRepr::Tagged { .. } => {
                        let tag = builder
                            .build_extract_value(operand.into_struct_value(), 0, "variant_tag")
                            .map_err(|error| {
                                CodegenError::backend(
                                    format!(
                                        "variant_test tag @{symbol}: {error}",
                                        symbol = function.symbol()
                                    ),
                                    error,
                                )
                            })?
                            .into_int_value();
                        builder
                            .build_int_compare(
                                IntPredicate::EQ,
                                tag,
                                tag.get_type().const_int(variant.index() as u64, false),
                                &name,
                            )
                            .map_err(|error| {
                                CodegenError::backend(
                                    format!(
                                        "variant_test @{symbol}: {error}",
                                        symbol = function.symbol()
                                    ),
                                    error,
                                )
                            })?
                            .into()
                    }
                };
                self.temps.insert(*out, result);
            }
            Instruction::VariantPayloadProject {
                out,
                operand,
                field,
            } => {
                if !self.enums.contains_variant_field(*field) {
                    return Err(CodegenError::internal(format!(
                        "variant_payload_project @{} carries a variant field reference that is invalid for this module",
                        function.symbol()
                    )));
                }
                let variant = field.variant();
                let enum_id = variant.definition();
                let operand_ty = function.value_ty(self.globals_arena, *operand);
                if operand_ty != LirType::Enum(enum_id) {
                    return Err(CodegenError::internal(format!(
                        "variant_payload_project @{} expects e{}, got {}",
                        function.symbol(),
                        enum_id.into_raw(),
                        operand_ty.dump()
                    )));
                }
                let expected_ty = self.enums.variant_field_type(*field).ok_or_else(|| {
                    CodegenError::internal(format!(
                        "variant_payload_project @{} has an invalid field {} for e{} v{}",
                        function.symbol(),
                        field.index(),
                        enum_id.into_raw(),
                        variant.index()
                    ))
                })?;
                if function.temps[*out].ty != expected_ty {
                    return Err(CodegenError::internal(format!(
                        "variant_payload_project @{} produces {}, expected {}",
                        function.symbol(),
                        function.temps[*out].ty.dump(),
                        expected_ty.dump()
                    )));
                }

                let def = &self.enums[enum_id];
                let name = format!("t{}", out.into_raw().into_u32());
                let result: BasicValueEnum = match &def.repr {
                    // A niche payload is the provenance-preserving carrier
                    // itself. `variant_field_type` above proves that this is
                    // exactly field zero of the payload variant.
                    EnumRepr::Niche { .. } => self.value(*operand)?,
                    EnumRepr::Integral { .. } => {
                        return Err(CodegenError::internal(
                            "integral enum variants have no payload".into(),
                        ));
                    }
                    EnumRepr::Tagged { variants, .. } => {
                        let slot = self.tagged_operand_slot(*operand, "variant_payload_project")?;
                        let field =
                            &variants[variant.index() as usize].fields[field.index() as usize];
                        let field_ptr =
                            self.enum_field_ptr(slot, field.offset, "variant_payload_field_ptr")?;
                        let field_ty = basic_ty(
                            context,
                            self.structs,
                            self.enums,
                            self.managed_address_space,
                            &field.ty,
                        )?;
                        builder
                            .build_load(field_ty, field_ptr, &name)
                            .map_err(|error| {
                                CodegenError::backend(
                                    format!(
                                        "variant_payload_project @{symbol}: {error}",
                                        symbol = function.symbol()
                                    ),
                                    error,
                                )
                            })?
                    }
                };
                self.temps.insert(*out, result);
            }
            _ => unreachable!("instruction dispatcher routes only enum instructions"),
        }
        Ok(())
    }
}
