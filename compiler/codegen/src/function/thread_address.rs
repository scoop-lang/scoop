//! Reuse stable native thread addresses after their first actual use.

use super::*;

impl<'ctx> FnEmitter<'_, 'ctx> {
    pub(super) fn runtime_thread_pointer(
        &self,
        builder: &inkwell::builder::Builder<'ctx>,
        symbol: scoop_lir::RuntimeAbiSymbolV1,
        name: &str,
    ) -> Result<PointerValue<'ctx>, CodegenError> {
        let target = self.profile.lir_target_profile();
        let ptr = ptr_ty(self.context);
        if matches!(
            symbol.machine_contract(target),
            scoop_lir::CompilerNativeContractV1::Function { .. }
        ) {
            let getter = self.native_boundary_fn(
                symbol.logical_symbol_for_target(target),
                ptr.fn_type(&[], false),
            );
            return Ok(builder
                .build_call(getter, &[], name)
                .map_err(context_error)?
                .try_as_basic_value()
                .basic()
                .expect("thread accessor returns a pointer")
                .into_pointer_value());
        }
        let symbol = symbol.logical_symbol();
        let global = self.llvm.get_global(symbol).unwrap_or_else(|| {
            let global = self.llvm.add_global(ptr, None, symbol);
            global.set_thread_local(self.gc.thread.is_tls());
            global
        });
        Ok(builder
            .build_load(ptr, global.as_pointer_value(), name)
            .map_err(context_error)?
            .into_pointer_value())
    }

    fn thread_address(
        &mut self,
        symbol: scoop_lir::RuntimeAbiSymbolV1,
        name: &str,
        cache: Option<PointerValue<'ctx>>,
    ) -> Result<(PointerValue<'ctx>, Option<PointerValue<'ctx>>), CodegenError> {
        let context = self.context;
        let builder = self.builder;
        let ptr = ptr_ty(context);
        if self.gc.thread != (crate::target::gc::ThreadAddress::Tls { cache: true }) {
            return Ok((self.runtime_thread_pointer(builder, symbol, name)?, None));
        }
        let slot = match cache {
            Some(slot) => slot,
            None => {
                let entry_builder = context.create_builder();
                match self.entry_block.get_first_instruction() {
                    Some(first) => entry_builder.position_at(self.entry_block, &first),
                    None => entry_builder.position_at_end(self.entry_block),
                }
                let slot = entry_builder
                    .build_alloca(ptr, &format!("{name}_cache"))
                    .map_err(context_error)?;
                entry_builder
                    .build_store(slot, ptr.const_null())
                    .map_err(context_error)?;
                slot
            }
        };
        let cached = builder
            .build_load(ptr, slot, &format!("{name}_cached"))
            .map_err(context_error)?
            .into_pointer_value();
        let ready = builder
            .build_is_not_null(cached, &format!("{name}_ready"))
            .map_err(context_error)?;
        let previous = builder
            .get_insert_block()
            .expect("thread address lookup has an active block");
        let load = context.append_basic_block(
            self.llvm_function,
            &format!("{name}.load.{}", self.allocation_index),
        );
        let continuation = context.append_basic_block(
            self.llvm_function,
            &format!("{name}.ready.{}", self.allocation_index),
        );
        builder
            .build_conditional_branch(ready, continuation, load)
            .map_err(context_error)?;
        builder.position_at_end(load);
        let loaded = self.runtime_thread_pointer(builder, symbol, name)?;
        // Keep TLS address resolution on the first-use edge. Runtime calls
        // already stay there without requiring a volatile operation.
        if let Some(load) = loaded.as_instruction_value()
            && load.get_opcode() == inkwell::values::InstructionOpcode::Load
        {
            load.set_volatile(true).map_err(context_error)?;
        }
        builder.build_store(slot, loaded).map_err(context_error)?;
        builder
            .build_unconditional_branch(continuation)
            .map_err(context_error)?;
        builder.position_at_end(continuation);
        let phi = builder
            .build_phi(ptr, &format!("{name}_value"))
            .map_err(context_error)?;
        phi.add_incoming(&[(&cached, previous), (&loaded, load)]);
        Ok((phi.as_basic_value().into_pointer_value(), Some(slot)))
    }

    pub(super) fn allocation_context(&mut self) -> Result<PointerValue<'ctx>, CodegenError> {
        let (address, cache) = self.thread_address(
            scoop_lir::RuntimeAbiSymbolV1::AllocationContext,
            "allocation_context",
            self.allocation_context_slot,
        )?;
        self.allocation_context_slot = cache;
        Ok(address)
    }

    pub(super) fn task_context_slot(&mut self) -> Result<PointerValue<'ctx>, CodegenError> {
        let (address, cache) = self.thread_address(
            scoop_lir::RuntimeAbiSymbolV1::ContextSlot,
            "task_context_slot",
            self.task_context_slot_cache,
        )?;
        self.task_context_slot_cache = cache;
        Ok(address)
    }
}

fn context_error(error: impl std::fmt::Display) -> CodegenError {
    CodegenError::internal(format!("reuse thread address: {error}"))
}
