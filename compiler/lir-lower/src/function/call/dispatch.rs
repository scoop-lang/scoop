//! Dynamic destinations consume their mandatory receiver separately.

use super::*;

#[derive(Clone, Copy)]
pub(super) enum MethodDispatch {
    Virtual(u32),
    Interface(mir::InterfaceId, u32),
}

pub(super) use abi::plans::FunctionDispatch;

impl FunctionLowerer<'_> {
    pub(super) fn lower_method_call(
        &mut self,
        dispatch: MethodDispatch,
        callee: mir::DispatchCallee,
        receiver: &mir::Expr,
        arguments: &[mir::Expr],
        result_slot: Option<lir::LocalId>,
    ) -> StorageResult<lir::Value> {
        let (mut signature, effect) = match callee {
            mir::DispatchCallee::User(id) => (
                self.target.projection.function_signatures[&id].clone(),
                self.module.functions[id].gc_effect,
            ),
            mir::DispatchCallee::Monomorphized(id) => {
                let id = self.module.meta.instances[id].function;
                (
                    self.target.projection.function_signatures[&id].clone(),
                    self.module.functions[id].gc_effect,
                )
            }
            mir::DispatchCallee::External(id) => {
                let callable = &self.target.projection.external_callables
                    [self.target.projection.external_callable_map[&id]];
                let effect = match callable.gc_effect() {
                    lir::GcEffect::Managed => mir::GcEffect::Managed,
                    lir::GcEffect::NoGc => mir::GcEffect::NoGc,
                };
                (callable.signature().clone(), effect)
            }
        };
        assert_eq!(
            arguments.len() + 1,
            signature.logical_argument_count(),
            "method call arity"
        );
        let (receiver, dispatch) = match dispatch {
            MethodDispatch::Interface(interface, method) => {
                let (receiver, interface, slot) = self
                    .target
                    .projection
                    .type_descriptors
                    .interface_layouts
                    .call_receiver(receiver, interface, method);
                (receiver, MethodDispatch::Interface(interface, slot))
            }
            _ => (receiver, dispatch),
        };
        let receiver = self.lower_expr(receiver)?;
        let arguments = arguments
            .iter()
            .map(|argument| self.lower_expr(argument))
            .collect::<StorageResult<Vec<_>>>()?;
        let (table, kind, slot, receiver) = match dispatch {
            MethodDispatch::Virtual(slot) => {
                let descriptor = self.load_at_offset(
                    receiver,
                    self.target
                        .projection
                        .context
                        .object_type_descriptor_offset(),
                    lir::METADATA_PTR,
                );
                let table = self.load_at_offset(
                    lir::Value::Temp(descriptor),
                    self.target
                        .projection
                        .context
                        .type_descriptor_vtable_offset(),
                    lir::METADATA_PTR,
                );
                (
                    lir::Value::Temp(table),
                    lir::DispatchKind::Virtual,
                    slot,
                    receiver,
                )
            }
            MethodDispatch::Interface(_, slot) => {
                let table = self.interface_component(receiver, 1);
                let receiver = self.interface_component(receiver, 0);
                let key = abi::plans::DynamicCall::Interface(abi::plans::MethodCallable::new(
                    self.module,
                    callee,
                ));
                signature = self
                    .target
                    .projection
                    .signatures
                    .plans
                    .scoop(self.target.projection.signatures.requests.dynamic[&key])
                    .clone();
                (table, lir::DispatchKind::Interface, slot, receiver)
            }
        };
        let destination = self.dispatch_destination(table, kind, slot, effect);
        let args = std::iter::once(receiver).chain(arguments).collect();
        self.emit_non_native_call_with_signature(destination, &signature, args, result_slot)
    }

    pub(super) fn lower_function_call(
        &mut self,
        dispatch: FunctionDispatch,
        function_type: mir::FunctionTypeId,
        receiver: &mir::Expr,
        arguments: &[mir::Expr],
        result_ty: &mir::Type,
        result_slot: Option<lir::LocalId>,
    ) -> StorageResult<lir::Value> {
        let key = abi::plans::FunctionExecution::new(
            self.module,
            dispatch,
            function_type,
            arguments,
            result_ty,
        );
        let signature = self
            .target
            .projection
            .signatures
            .plans
            .scoop(
                self.target.projection.signatures.requests.dynamic
                    [&abi::plans::DynamicCall::Function(key)],
            )
            .clone();
        let receiver = self.lower_expr(receiver)?;
        let arguments = arguments
            .iter()
            .map(|argument| self.lower_expr(argument))
            .collect::<StorageResult<Vec<_>>>()?;
        let destination = match dispatch {
            FunctionDispatch::Closure => self.managed_dispatch_destination(
                receiver,
                lir::DispatchKind::Closure,
                self.target
                    .projection
                    .context
                    .closure_invoke_dispatch_slot(),
            ),
            FunctionDispatch::Bridge => {
                let descriptor = self.load_at_offset(
                    receiver,
                    self.target
                        .projection
                        .context
                        .object_type_descriptor_offset(),
                    lir::METADATA_PTR,
                );
                let table = self.load_at_offset(
                    lir::Value::Temp(descriptor),
                    self.target
                        .projection
                        .context
                        .type_descriptor_vtable_offset(),
                    lir::METADATA_PTR,
                );
                self.managed_dispatch_destination(
                    lir::Value::Temp(table),
                    lir::DispatchKind::FunctionBridge,
                    0,
                )
            }
        };
        let args = std::iter::once(receiver).chain(arguments).collect();
        self.emit_non_native_call_with_signature(destination, &signature, args, result_slot)
    }
}
