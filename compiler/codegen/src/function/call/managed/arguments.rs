use super::*;

impl<'ctx> FnEmitter<'_, 'ctx> {
    pub(super) fn physical_call_arguments(
        &self,
        arguments: &[scoop_lir::AbiCallArgument],
        signature: &scoop_lir::ScoopAbiSignature,
        result: &TypedCallResult<'_>,
        live: Option<&MaterializedStatepointLive<'ctx>>,
    ) -> Result<Vec<BasicValueEnum<'ctx>>, CodegenError> {
        let mut values = Vec::with_capacity(
            arguments.len() + usize::from(matches!(result, TypedCallResult::Indirect { .. })),
        );
        if let TypedCallResult::Indirect { storage, .. } = result {
            values.push(self.local_pointer(*storage)?.into());
        }
        for (argument, convention) in arguments.iter().zip(signature.arguments()) {
            match *argument {
                scoop_lir::AbiCallArgument::ElidedZst(_) => {}
                scoop_lir::AbiCallArgument::Direct(logical) => {
                    let value = self.typed_call_argument_value(logical, live)?;
                    if let scoop_lir::AbiArgument::Direct(scoop_lir::AbiDirectValue::DirectParts(
                        parts,
                    )) = convention
                    {
                        let mut physical = self.outgoing_parts(parts, value)?;
                        if parts.coercion() == scoop_lir::AbiCoercion::interface()
                            && let Some(object) =
                                live.and_then(|live| live.interface_object(logical))
                        {
                            physical[0] = object.into();
                        }
                        values.extend(physical);
                    } else {
                        values.push(value);
                    }
                }
                scoop_lir::AbiCallArgument::Indirect(storage) => {
                    let scoop_lir::AbiArgument::Indirect(_, passing) = convention else {
                        return Err(CodegenError::internal(
                            "indirect argument needs an indirect convention".into(),
                        ));
                    };
                    let pointer = self.local_pointer(storage.local())?;
                    let allocation = pointer
                        .as_instruction_value()
                        .expect("local storage has an alloca");
                    let required = u32::try_from(passing.alignment().get()).map_err(|error| {
                        CodegenError::internal_cause(
                            "indirect argument alignment exceeds LLVM limits".into(),
                            error,
                        )
                    })?;
                    let current = allocation.get_alignment().map_err(|error| {
                        CodegenError::backend(format!("read argument alignment: {error}"), error)
                    })?;
                    if required > current {
                        allocation.set_alignment(required).map_err(|error| {
                            CodegenError::backend(format!("align argument slot: {error}"), error)
                        })?;
                    }
                    values.push(pointer.into());
                }
            }
        }
        Ok(values)
    }
}
