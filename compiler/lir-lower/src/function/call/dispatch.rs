//! Native table loads and calling conventions for bound dynamic sites.
use super::*;
use abi::logical::MethodCallable;
use lir::{DispatchKind as Kind, Value};

impl<'a> FunctionLowerer<'a> {
    pub(super) fn lower_dispatch_call(
        &mut self,
        call: &mir::Call,
        result_ty: &mir::Type,
        result_slot: Option<lir::LocalId>,
    ) -> StorageResult<Value> {
        let projection = self.target.projection;
        let (site, receiver, arguments) =
            self.dispatch_operands(call, &projection.type_descriptors.interface_layouts)?;
        let module = self.module;
        let dynamic = || {
            projection
                .signatures
                .dynamic(&site.request(module, &call.args, result_ty))
        };
        let (signature, destination, receiver) = match site {
            Dispatch::Virtual { method, slot, .. } => {
                let (signature, effect) = self.method_entry(method);
                let table = self.virtual_table(receiver);
                let target = self.dispatch_destination(table, Kind::Virtual, slot, effect);
                (signature, target, receiver)
            }
            Dispatch::Interface { method, slot, .. } => {
                let (_, effect) = self.method_entry(method);
                let table = self.interface_component(receiver, 1);
                let target = self.dispatch_destination(table, Kind::Interface, slot, effect);
                (dynamic(), target, self.interface_component(receiver, 0))
            }
            Dispatch::Closure(_) => {
                let slot = projection.context.closure_invoke_dispatch_slot();
                let target = self.dispatch_destination(
                    receiver,
                    Kind::Closure,
                    slot,
                    mir::GcEffect::Managed,
                );
                (dynamic(), target, receiver)
            }
            Dispatch::Bridge(_) => {
                let table = self.virtual_table(receiver);
                let target = self.dispatch_destination(
                    table,
                    Kind::FunctionBridge,
                    0,
                    mir::GcEffect::Managed,
                );
                (dynamic(), target, receiver)
            }
            Dispatch::Pointer(id, mode) => {
                return self.lower_native_pointer_call(id, receiver, mode, arguments, result_slot);
            }
        };
        assert_eq!(
            arguments.len() + 1,
            signature.logical_argument_count(),
            "dispatch call arity"
        );
        let args = std::iter::once(receiver).chain(arguments).collect();
        self.emit_non_native_call_with_signature(destination, signature, args, result_slot)
    }

    fn method_entry(&self, method: MethodCallable) -> (&'a lir::ScoopAbiSignature, mir::GcEffect) {
        let projection = self.target.projection;
        match method {
            MethodCallable::Local(id) => (
                projection.signatures.definition(id),
                self.module.functions[id].gc_effect,
            ),
            MethodCallable::External(id) => {
                let callable =
                    &projection.external_callables[projection.external_callable_map[&id]];
                let effect = match callable.gc_effect() {
                    lir::GcEffect::Managed => mir::GcEffect::Managed,
                    lir::GcEffect::NoGc => mir::GcEffect::NoGc,
                };
                (callable.signature(), effect)
            }
        }
    }

    fn virtual_table(&mut self, receiver: Value) -> Value {
        let context = self.target.projection.context;
        let descriptor = self.load_at_offset(
            receiver,
            context.object_type_descriptor_offset(),
            lir::METADATA_PTR,
        );
        Value::Temp(self.load_at_offset(
            Value::Temp(descriptor),
            context.type_descriptor_vtable_offset(),
            lir::METADATA_PTR,
        ))
    }
}
