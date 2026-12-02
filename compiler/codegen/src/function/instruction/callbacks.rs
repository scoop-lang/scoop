use super::*;

impl<'ctx> FnEmitter<'_, 'ctx> {
    pub(super) fn emit_callback_instruction(
        &mut self,
        instruction: &Instruction,
    ) -> Result<(), CodegenError> {
        let context = self.context;
        let builder = self.builder;
        let function = self.function;
        match instruction {
            Instruction::FunctionAddress { out, target } => {
                if function.temps[*out].ty != scoop_lir::CODE_PTR {
                    return Err(CodegenError::internal(format!(
                        "function_address @{} must produce ptr<code>",
                        function.symbol()
                    )));
                }
                let symbol = match target {
                    scoop_lir::FunctionAddressTarget::Local(reference) => {
                        self.functions[reference.declaration().into_u32() as usize].symbol()
                    }
                    scoop_lir::FunctionAddressTarget::CallbackTrampoline(bridge) => {
                        self.callback_bridges[*bridge].trampoline.entry().symbol()
                    }
                };
                let function_value = self.llvm.get_function(symbol).ok_or_else(|| {
                    CodegenError::internal(format!(
                        "function_address @{}: unknown function @{}",
                        function.symbol(),
                        symbol
                    ))
                })?;
                self.temps.insert(
                    *out,
                    function_value.as_global_value().as_pointer_value().into(),
                );
            }
            Instruction::ForeignCallbackRegister {
                out,
                bridge,
                closure,
            } => {
                let bridge = &self.foreign_callback_bridges[*bridge];
                let family = &self.foreign_callback_families[bridge.family];
                let closure_ty = function.value_ty(self.globals_arena, *closure);
                let out_ty = &function.temps[*out].ty;
                if closure_ty != scoop_lir::MANAGED_PTR
                    || out_ty != &LirType::Struct(family.callback)
                {
                    return Err(CodegenError::internal(format!(
                        "foreign callback registration @{} requires a managed closure and its exact nominal callback result, got closure {} and result {}",
                        function.symbol(),
                        closure_ty.dump(),
                        out_ty.dump()
                    )));
                }
                let closure = self.value(*closure)?.into_pointer_value();
                let adapter = self
                    .llvm
                    .get_function(
                        self.functions[bridge.adapter.declaration().into_u32() as usize].symbol(),
                    )
                    .ok_or_else(|| {
                        CodegenError::internal(format!(
                            "foreign callback adapter @{} was not emitted",
                            self.functions[bridge.adapter.declaration().into_u32() as usize]
                                .symbol()
                        ))
                    })?
                    .as_global_value()
                    .as_pointer_value();
                let signature = self
                    .llvm
                    .get_global(bridge.trampoline.signature_descriptor_symbol())
                    .expect("foreign callback signature descriptor is declared")
                    .as_pointer_value();
                let register = self.gc_leaf_fn(
                    scoop_lir::RuntimeAbiSymbolV1::CallbackRegister.logical_symbol(),
                    ptr_ty(context).fn_type(
                        &[
                            managed_ptr_ty(context, self.managed_address_space).into(),
                            ptr_ty(context).into(),
                            ptr_ty(context).into(),
                            context.i32_type().into(),
                        ],
                        false,
                    ),
                );
                let mode = family
                    .modes
                    .runtime_code(bridge.mode)
                    .expect("validated callback bridge mode belongs to its family");
                let callback_context = builder
                    .build_call(
                        register,
                        &[
                            closure.into(),
                            adapter.into(),
                            signature.into(),
                            context.i32_type().const_int(u64::from(mode), false).into(),
                        ],
                        "foreign_callback_context",
                    )
                    .map_err(|error| {
                        CodegenError::backend(
                            format!("foreign callback registration: {error}"),
                            error,
                        )
                    })?
                    .try_as_basic_value()
                    .basic()
                    .expect("callback registration returns a context")
                    .into_pointer_value();
                let trampoline = self
                    .llvm
                    .get_function(bridge.trampoline.entry().symbol())
                    .expect("foreign callback trampoline is declared")
                    .as_global_value()
                    .as_pointer_value();
                let ty = basic_ty(
                    context,
                    self.structs,
                    self.enums,
                    self.managed_address_space,
                    &function.temps[*out].ty,
                )?
                .into_struct_type();
                let value = builder
                    .build_insert_value(ty.get_undef(), trampoline, 0, "callback_function")
                    .and_then(|value| {
                        builder.build_insert_value(
                            value.into_struct_value(),
                            callback_context,
                            1,
                            "callback_value",
                        )
                    })
                    .map_err(|error| {
                        CodegenError::backend(
                            format!("construct foreign callback value: {error}"),
                            error,
                        )
                    })?;
                self.temps.insert(*out, value.into_struct_value().into());
            }
            Instruction::ForeignCallbackOperation(operation) => {
                let family = &self.foreign_callback_families[operation.family()];
                let callback = self.value(operation.callback())?.into_struct_value();
                let function_pointer = builder
                    .build_extract_value(callback, 0, "callback_function")
                    .map_err(|error| {
                        CodegenError::backend(format!("extract callback function: {error}"), error)
                    })?
                    .into_pointer_value();
                let callback_context = builder
                    .build_extract_value(callback, 1, "callback_context")
                    .map_err(|error| {
                        CodegenError::backend(format!("extract callback context: {error}"), error)
                    })?
                    .into_pointer_value();
                match *operation {
                    scoop_lir::ForeignCallbackOperation::Retain { out, .. } => {
                        let retain = self.gc_leaf_fn(
                            scoop_lir::RuntimeAbiSymbolV1::CallbackRetain.logical_symbol(),
                            ptr_ty(context).fn_type(&[ptr_ty(context).into()], false),
                        );
                        let retained = builder
                            .build_call(retain, &[callback_context.into()], "retained_context")
                            .map_err(|error| {
                                CodegenError::backend(
                                    format!("retain foreign callback: {error}"),
                                    error,
                                )
                            })?
                            .try_as_basic_value()
                            .basic()
                            .expect("retain returns a context")
                            .into_pointer_value();
                        let ty = basic_ty(
                            context,
                            self.structs,
                            self.enums,
                            self.managed_address_space,
                            &function.temps[out].ty,
                        )?
                        .into_struct_type();
                        let value = builder
                            .build_insert_value(
                                ty.get_undef(),
                                function_pointer,
                                0,
                                "callback_function",
                            )
                            .and_then(|value| {
                                builder.build_insert_value(
                                    value.into_struct_value(),
                                    retained,
                                    1,
                                    "retained_callback",
                                )
                            })
                            .map_err(|error| {
                                CodegenError::backend(
                                    format!("construct retained callback: {error}"),
                                    error,
                                )
                            })?;
                        self.temps.insert(out, value.into_struct_value().into());
                    }
                    scoop_lir::ForeignCallbackOperation::Release { .. } => {
                        let release = self.gc_leaf_fn(
                            scoop_lir::RuntimeAbiSymbolV1::CallbackRelease.logical_symbol(),
                            context
                                .void_type()
                                .fn_type(&[ptr_ty(context).into()], false),
                        );
                        builder
                            .build_call(release, &[callback_context.into()], "")
                            .map_err(|error| {
                                CodegenError::backend(
                                    format!("release foreign callback: {error}"),
                                    error,
                                )
                            })?;
                    }
                    scoop_lir::ForeignCallbackOperation::Failure { out, .. } => {
                        let failure = self.gc_leaf_fn(
                            scoop_lir::RuntimeAbiSymbolV1::CallbackFailure.logical_symbol(),
                            managed_ptr_ty(context, self.managed_address_space)
                                .fn_type(&[ptr_ty(context).into()], false),
                        );
                        let value = builder
                            .build_call(failure, &[callback_context.into()], "callback_failure")
                            .map_err(|error| {
                                CodegenError::backend(
                                    format!("query callback failure: {error}"),
                                    error,
                                )
                            })?
                            .try_as_basic_value()
                            .basic()
                            .expect("failure query returns a nullable managed reference");
                        self.temps.insert(out, value);
                    }
                    scoop_lir::ForeignCallbackOperation::State {
                        out,
                        invalid_message,
                        ..
                    } => {
                        let state = self.gc_leaf_fn(
                            scoop_lir::RuntimeAbiSymbolV1::CallbackState.logical_symbol(),
                            context.i32_type().fn_type(&[ptr_ty(context).into()], false),
                        );
                        let state = builder
                            .build_call(state, &[callback_context.into()], "callback_state")
                            .map_err(|error| {
                                CodegenError::backend(
                                    format!("query callback state: {error}"),
                                    error,
                                )
                            })?
                            .try_as_basic_value()
                            .basic()
                            .expect("state query returns a tag")
                            .into_int_value();
                        let valid = builder
                            .build_int_compare(
                                IntPredicate::ULE,
                                state,
                                context.i32_type().const_int(3, false),
                                "callback_state_valid",
                            )
                            .map_err(|error| {
                                CodegenError::backend(
                                    format!("validate callback state: {error}"),
                                    error,
                                )
                            })?;
                        let valid_block =
                            context.append_basic_block(self.llvm_function, "callback_state_valid");
                        let invalid_block = context
                            .append_basic_block(self.llvm_function, "callback_state_invalid");
                        builder
                            .build_conditional_branch(valid, valid_block, invalid_block)
                            .map_err(|error| {
                                CodegenError::backend(
                                    format!("branch on callback state: {error}"),
                                    error,
                                )
                            })?;
                        builder.position_at_end(invalid_block);
                        let trap = self.gc_leaf_fn(
                            scoop_lir::RuntimeAbiSymbolV1::LirCall(
                                scoop_lir::RuntimeFunction::NoGc(
                                    scoop_lir::NoGcRuntimeFunction::Fatal,
                                ),
                            )
                            .logical_symbol(),
                            context
                                .void_type()
                                .fn_type(&[ptr_ty(context).into()], false),
                        );
                        let reason = self.value(Value::Global(invalid_message))?;
                        let call =
                            builder
                                .build_call(trap, &[reason.into()], "")
                                .map_err(|error| {
                                    CodegenError::backend(
                                        format!("trap invalid callback state: {error}"),
                                        error,
                                    )
                                })?;
                        self.mark_stack_trace_site(call);
                        builder.build_unreachable().map_err(|error| {
                            CodegenError::backend(
                                format!("trap invalid callback state: {error}"),
                                error,
                            )
                        })?;
                        builder.position_at_end(valid_block);
                        let states = family.states;
                        let enum_id = states.definition();
                        let EnumRepr::Tagged {
                            tag: width,
                            size,
                            align,
                            ..
                        } = &self.enums[enum_id].repr
                        else {
                            unreachable!("validated callback state enum uses a tagged layout")
                        };
                        let tag_ty = crate::llvm_types::integer_ty(context, *width);
                        let state_tag = |wire_code: u64,
                                         variant: scoop_lir::LirVariantRef,
                                         fallback: inkwell::values::IntValue<'ctx>|
                         -> Result<_, CodegenError> {
                            let matches = builder
                                .build_int_compare(
                                    IntPredicate::EQ,
                                    state,
                                    context.i32_type().const_int(wire_code, false),
                                    "callback_state_case",
                                )
                                .map_err(|error| {
                                    CodegenError::backend(
                                        format!("decode callback state: {error}"),
                                        error,
                                    )
                                })?;
                            builder
                                .build_select(
                                    matches,
                                    tag_ty.const_int(u64::from(variant.index()), false),
                                    fallback,
                                    "callback_state_tag",
                                )
                                .map(|value| value.into_int_value())
                                .map_err(|error| {
                                    CodegenError::backend(
                                        format!("decode callback state: {error}"),
                                        error,
                                    )
                                })
                        };
                        let state = state_tag(
                            2,
                            states.completed(),
                            tag_ty.const_int(u64::from(states.failed().index()), false),
                        )?;
                        let state = state_tag(1, states.active(), state)?;
                        let state = state_tag(0, states.registered(), state)?;
                        let ty = tagged_ty(
                            context,
                            self.managed_address_space,
                            *width,
                            *size,
                            *align,
                            &self.enums[enum_id].scan,
                        )?;
                        let slot = self.entry_alloca(ty.into(), "callback_state_value")?;
                        builder
                            .build_store(slot, ty.const_zero())
                            .map_err(|error| {
                                CodegenError::backend(
                                    format!("zero callback state: {error}"),
                                    error,
                                )
                            })?;
                        let tag = self.tag_ptr(slot, ty)?;
                        builder.build_store(tag, state).map_err(|error| {
                            CodegenError::backend(
                                format!("construct callback state: {error}"),
                                error,
                            )
                        })?;
                        let value = builder
                            .build_load(ty, slot, "callback_state_value")
                            .map_err(|error| {
                                CodegenError::backend(
                                    format!("load callback state: {error}"),
                                    error,
                                )
                            })?;
                        self.temps.insert(out, value);
                    }
                }
            }
            _ => unreachable!("instruction dispatcher routes only callback instructions"),
        }
        Ok(())
    }
}
