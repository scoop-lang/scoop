use super::*;
use lir::{
    LirType as T, Value,
    wasm::{HeapRef, HeapTypeId},
};
use mir::Type as M;

fn reference(heap: HeapTypeId) -> T {
    T::EngineRef(HeapRef {
        heap,
        nullable: false,
    })
}

impl<'a> FunctionLowerer<'a, Wasm<'a>> {
    pub(super) fn cast(&mut self, object: Value, target: HeapTypeId) -> Value {
        let out = self.new_temp(reference(target));
        self.emit(Operation::Cast {
            out,
            object,
            target,
        });
        Value::Temp(out)
    }

    fn table(&mut self, object: Value, target: HeapTypeId) -> Value {
        let out = self.new_temp(reference(target));
        self.emit(Operation::InterfaceTable {
            out,
            object,
            target,
        });
        Value::Temp(out)
    }

    pub(super) fn convert_reference(&mut self, object: Value, ty: &M) -> StorageResult<Value> {
        match ty {
            M::Interface(_) => {
                let target = self.target.projection.heap_id(self.module, ty);
                let table = self.table(object, target);
                Ok(self.make_aggregate(ty, vec![object, table]))
            }
            M::Any | M::Function(_) => Ok(object),
            M::Class(_) | M::String | M::Context(_) => {
                Ok(self.cast(object, self.target.projection.heap_id(self.module, ty)))
            }
            M::Enum(id, _) if metadata::niche_payload(&self.module.enums[*id]).is_some() => {
                Ok(object)
            }
            _ => Err(Invalid("expected a reference conversion")),
        }
    }

    pub(super) fn checked_type(&self, ty: &M) -> StorageResult<HeapTypeId> {
        match ty {
            M::Class(_) | M::String | M::Interface(_) | M::Any | M::Function(_) | M::Context(_) => {
                Ok(self.target.projection.heap_id(self.module, ty))
            }
            _ => self.box_type(ty),
        }
    }

    fn box_type(&self, payload: &M) -> StorageResult<HeapTypeId> {
        let boxed = self
            .module
            .meta
            .boxed_types
            .iter()
            .find(|boxed| boxed.payload() == payload)
            .ok_or(Invalid("missing boxed value type"))?;
        Ok(self
            .target
            .projection
            .heap_id(self.module, &M::Class(boxed.class())))
    }

    fn allocate(&mut self, heap: HeapTypeId) -> Value {
        let out = self.new_temp(reference(heap));
        self.emit(Operation::StructNew { out, heap });
        Value::Temp(out)
    }

    pub(super) fn boxed(&mut self, operand: &mir::Expr, ty: &M) -> StorageResult<Value> {
        let value = self.lower_expr(operand)?;
        let owner = self.box_type(&operand.ty)?;
        let object = self.allocate(owner);
        self.emit(Operation::StructSet {
            object,
            field: Field { owner, index: 0 },
            value,
        });
        self.convert_reference(object, ty)
    }

    pub(super) fn unbox(&mut self, operand: &mir::Expr, ty: &M) -> StorageResult<Value> {
        let value = self.lower_expr(operand)?;
        let object = self.reference_object(value, &operand.ty);
        let owner = self.box_type(ty)?;
        let object = self.cast(object, owner);
        let ty = self.value_type(ty);
        let out = self.new_temp(ty);
        self.emit(Operation::StructGet {
            out,
            object,
            field: Field { owner, index: 0 },
        });
        Ok(Value::Temp(out))
    }

    pub(super) fn closure(
        &mut self,
        class: mir::ClosureClassId,
        captures: &[mir::ClosureCaptureInit],
    ) -> StorageResult<Value> {
        let owner = self.target.projection.closure(self.module, class);
        let object = self.allocate(owner);
        for capture in captures {
            let field = self.target.projection.captures[&class][capture.field() as usize];
            let value = self.lower_expr(capture.value())?;
            self.emit(Operation::StructSet {
                object,
                field,
                value,
            });
        }
        Ok(object)
    }
}

impl<'a> FunctionLowerer<'a, Wasm<'a>> {
    pub(super) fn dispatch_call(&mut self, call: &mir::Call, ty: &M) -> StorageResult<Value> {
        use lir::wasm::{DispatchView as View, ValuePlan};
        use mir::CallTarget as Target;
        let projection = self.target.projection;
        let heap = |ty| projection.heap_id(self.module, ty);
        let (receiver, dispatch) = match &call.target {
            Target::NativePointer { receiver, .. } => (receiver.as_ref(), None),
            Target::Virtual { receiver, slot, .. } => (
                receiver.as_ref(),
                Some((&receiver.ty, View::Virtual(heap(&receiver.ty)), *slot)),
            ),
            Target::Interface {
                receiver,
                interface,
                slot,
                ..
            } => {
                let (receiver, id, slot) = projection
                    .interfaces
                    .call_receiver(receiver, *interface, *slot);
                (
                    receiver,
                    Some((&M::Any, View::Interface(heap(&M::Interface(id))), slot)),
                )
            }
            Target::Closure {
                receiver,
                function_type,
            }
            | Target::FunctionBridge {
                receiver,
                function_type,
            } => (
                receiver.as_ref(),
                Some((
                    &M::Any,
                    View::Closure(heap(&M::Function(*function_type))),
                    0,
                )),
            ),
            _ => return Err(Invalid("expected dynamic call")),
        };
        let plan = |ty: &M| {
            let kind = match ty {
                M::Integer(kind) => Some(integer_kind(*kind)),
                _ => None,
            };
            ValuePlan::new(&projection.ty(self.module, ty), kind).map_err(Invalid)
        };
        let parameters = dispatch
            .map(|(ty, ..)| ty)
            .into_iter()
            .chain(call.args.iter().map(|arg| &arg.ty))
            .map(plan)
            .collect::<StorageResult<_>>()?;
        let result = plan(ty)?;
        let receiver = self.lower_expr(receiver)?;
        let arguments = call
            .args
            .iter()
            .map(|arg| self.lower_expr(arg))
            .collect::<StorageResult<_>>()?;
        let out =
            (!result.components.is_empty()).then(|| self.new_temp(projection.ty(self.module, ty)));
        let signature = Box::new(CallAbi { parameters, result });
        self.emit(match dispatch {
            Some((_, view, slot)) => Operation::Dispatch {
                out,
                view,
                slot,
                receiver,
                arguments,
                signature,
            },
            None => Operation::Indirect {
                out,
                receiver,
                arguments,
                signature,
            },
        });
        Ok(match out {
            Some(out) => Value::Temp(out),
            None => self.unit_value(),
        })
    }
}
