use super::*;

mod dispatch;
mod emission;
mod native;
mod native_c;
mod protocol;
mod runtime;

use dispatch::{FunctionDispatch, MethodDispatch};
pub(super) use protocol::LoweredCallDestination;
use protocol::{NativeCallDestination, runtime_call_destination};

impl<'a> FunctionLowerer<'a> {
    pub(super) fn lower_call(
        &mut self,
        call: &mir::Call,
        result_ty: &mir::Type,
        result_slot: Option<lir::LocalId>,
    ) -> StorageResult<lir::Value> {
        let result = match &call.target {
            mir::CallTarget::NativePointer {
                function_type,
                receiver,
                call_mode,
            } => self.lower_native_pointer_call(
                *function_type,
                receiver,
                *call_mode,
                &call.args,
                result_slot,
            ),
            mir::CallTarget::Direct(callee) => match *callee {
                mir::Callee::User(id) => self.lower_local_call(id, &call.args, result_slot),
                mir::Callee::Monomorphized(id) => self.lower_local_call(
                    self.module.meta.instances[id].function,
                    &call.args,
                    result_slot,
                ),
                mir::Callee::External(id) => self.lower_external_call(
                    self.target.projection.external_callable_map[&id],
                    &call.args,
                    result_slot,
                ),
                mir::Callee::Extern(id) => {
                    self.lower_native_declaration_call(id, &call.args, result_slot)
                }
                mir::Callee::Runtime(function) => {
                    self.lower_runtime_call(function, &call.args, result_ty)
                }
            },
            mir::CallTarget::Virtual {
                callee,
                slot,
                receiver,
            } => self.lower_method_call(
                MethodDispatch::Virtual(*slot),
                *callee,
                receiver,
                &call.args,
                result_slot,
            ),
            mir::CallTarget::Interface {
                callee,
                interface,
                slot,
                receiver,
            } => self.lower_method_call(
                MethodDispatch::Interface(*interface, *slot),
                *callee,
                receiver,
                &call.args,
                result_slot,
            ),
            mir::CallTarget::Closure {
                function_type,
                receiver,
            } => self.lower_function_call(
                FunctionDispatch::Closure,
                *function_type,
                receiver,
                &call.args,
                result_ty,
                result_slot,
            ),
            mir::CallTarget::FunctionBridge {
                function_type,
                receiver,
            } => self.lower_function_call(
                FunctionDispatch::Bridge,
                *function_type,
                receiver,
                &call.args,
                result_ty,
                result_slot,
            ),
        }?;
        if (self.module.meta.profiling.instrumentation == scoop_profile::Instrumentation::Generate
            || self.module.meta.profiling.feedback.is_some())
            && let mir::CallTarget::Direct(callee) = call.target
            && let Some(marker) = &call.profile
            && let Some(target) = self.module.profile_callee(callee)
        {
            self.target
                .call_targets
                .profile_calls
                .entry(marker.resolve(&self.module.meta.profiling))
                .and_modify(|target| *target = None)
                .or_insert(Some(target));
        }
        Ok(result)
    }

    fn lower_local_call(
        &mut self,
        id: mir::FunctionId,
        arguments: &[mir::Expr],
        result_slot: Option<lir::LocalId>,
    ) -> StorageResult<lir::Value> {
        let signature = self.target.projection.function_signatures[&id].clone();
        assert_eq!(
            arguments.len(),
            signature.logical_argument_count(),
            "user call arity"
        );
        let args = arguments
            .iter()
            .map(|arg| self.lower_expr(arg))
            .collect::<StorageResult<Vec<_>>>()?;
        self.emit_non_native_call_with_signature(
            LoweredCallDestination::local(self.target.projection.local_function_map[&id]),
            &signature,
            args,
            result_slot,
        )
    }

    fn lower_external_call(
        &mut self,
        id: lir::ExternalCallableId,
        arguments: &[mir::Expr],
        result_slot: Option<lir::LocalId>,
    ) -> StorageResult<lir::Value> {
        let callable = &self.target.projection.external_callables[id];
        assert_eq!(
            arguments.len(),
            callable.signature().logical_argument_count(),
            "external call arity"
        );
        let effect = callable.gc_effect();
        let signature = callable.signature().clone();
        let args = arguments
            .iter()
            .map(|argument| self.lower_expr(argument))
            .collect::<StorageResult<Vec<_>>>()?;
        self.emit_non_native_call_with_signature(
            LoweredCallDestination::external(id, effect),
            &signature,
            args,
            result_slot,
        )
    }

    /// Load a value of `ty` at a fixed byte offset from a raw pointer.
    pub(super) fn load_at_offset(
        &mut self,
        object: lir::Value,
        offset: u64,
        ty: lir::LirType,
    ) -> lir::TempId {
        let out = self.new_temp(ty.clone());
        match ty {
            lir::LirType::MachineScalar(kind) => {
                assert!(
                    kind.is_atomic_state(),
                    "only compiler-owned coroutine state has heap storage"
                );
                self.push(lir::Instruction::MachineHeapLoad {
                    out,
                    kind,
                    object,
                    offset,
                });
            }
            _ => self.push(lir::Instruction::HeapLoad {
                out,
                object,
                offset,
            }),
        }
        out
    }

    /// Store a value of `ty` at a fixed byte offset. Compiler-owned state uses
    /// a closed instruction family so it cannot pass through a source `i64`
    /// heap operation before final LLVM lowering.
    pub(super) fn store_at_offset(
        &mut self,
        object: lir::Value,
        offset: u64,
        value: lir::Value,
        ty: lir::LirType,
    ) {
        match ty {
            lir::LirType::MachineScalar(kind) => {
                assert!(
                    kind.is_atomic_state(),
                    "only compiler-owned coroutine state has heap storage"
                );
                self.push(lir::Instruction::MachineHeapStore {
                    kind,
                    object,
                    offset,
                    value,
                });
            }
            _ => self.push(lir::Instruction::HeapStore {
                object,
                offset,
                value,
            }),
        }
    }
}
