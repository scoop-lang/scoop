//! Call lowering uses the planned component signature for each callee.
use super::*;
use lir::Value;
use mir::Type as M;

impl<'a> FunctionLowerer<'a, Wasm<'a>> {
    pub(super) fn wasm_call(
        &mut self,
        call: &mir::Call,
        ty: &mir::Type,
    ) -> StorageResult<lir::Value> {
        use mir::RuntimeFn as R;
        let target = match call.target {
            mir::CallTarget::Direct(mir::Callee::Runtime(
                op @ (R::InitializationEnter
                | R::InitializationFail
                | R::InitializationSucceed
                | R::InitializationFailure
                | R::InitializationCycleMessage),
            )) => return self.initialization(op, call, ty),
            mir::CallTarget::Direct(mir::Callee::Runtime(R::ThrowablePrintStackTrace)) => {
                let [exception] = call.args.as_slice() else {
                    return Err(Invalid("expected one throwable"));
                };
                let object = self.lower_expr(exception)?;
                let owner = self
                    .target
                    .projection
                    .throwable
                    .ok_or(Invalid("missing Throwable identity"))?;
                self.emit(Operation::PrintTrace { object, owner });
                return Ok(self.unit_value());
            }
            mir::CallTarget::Direct(mir::Callee::Runtime(
                op @ (R::StringConcat
                | R::StringByteAt
                | R::StringByteLength
                | R::StringCharacterAtByte
                | R::StringCompare),
            )) => {
                let args = call
                    .args
                    .iter()
                    .map(|arg| self.lower_expr(arg))
                    .collect::<StorageResult<Vec<_>>>()?;
                let owner = self
                    .target
                    .projection
                    .heap_id(self.module, &mir::Type::String);
                let ty = self.value_type(ty);
                let out = self.new_temp(ty);
                match (op, args.as_slice()) {
                    (R::StringConcat, [left, right]) => self.emit_string_concat(
                        out,
                        vec![
                            lir::StringConcatPart::Value(*left),
                            lir::StringConcatPart::Value(*right),
                        ],
                    ),
                    (R::StringByteLength, [string]) => self.emit(Operation::StructGet {
                        out,
                        object: *string,
                        field: Field { owner, index: 0 },
                    }),
                    (R::StringByteAt, [string, index]) => {
                        self.push(lir::Instruction::StringByteLoad {
                            out,
                            string: *string,
                            index: *index,
                        })
                    }
                    (R::StringCharacterAtByte, [string, index]) => {
                        self.emit(Operation::Character {
                            out,
                            string: *string,
                            index: *index,
                        })
                    }
                    (R::StringCompare, [a, b]) => {
                        self.emit(Operation::Compare { out, a: *a, b: *b })
                    }
                    _ => return Err(Invalid("wrong String runtime signature")),
                }
                return Ok(lir::Value::Temp(out));
            }
            mir::CallTarget::Direct(mir::Callee::Runtime(mir::RuntimeFn::PrepareThrowable {
                ..
            })) => {
                // Stack capture is disabled on this profile. Preserve the original object.
                let [exception] = call.args.as_slice() else {
                    return Err(Invalid("expected one throwable"));
                };
                return self.lower_expr(exception);
            }
            mir::CallTarget::Direct(mir::Callee::Extern(id)) => {
                let ext = &self.module.extern_functions[id];
                if !matches!(ext.abi, mir::ExternAbi::Scoop) || !ext.library.is_empty() {
                    return Err(Invalid("native call on WebAssembly GC"));
                }
                if ext.native_symbol == scoop_identity::WASM_ALLOCATION_OVERFLOW
                    && call.args.is_empty()
                    && *ty == mir::Type::Unit
                {
                    self.emit(Operation::AllocationOverflow);
                    return Ok(self.unit_value());
                }
                let import = lir::wasm::HostImport::from_symbol(&ext.native_symbol)
                    .ok_or(Invalid("unknown WebAssembly host function"))?;
                if import.parameter_count() != call.args.len()
                    || (import != lir::wasm::HostImport::Exit
                        && import.returns_i32() == (*ty == mir::Type::Unit))
                {
                    return Err(Invalid("invalid WebAssembly host signature"));
                }
                let arguments = call
                    .operands()
                    .map(|arg| self.lower_expr(arg))
                    .collect::<StorageResult<_>>()?;
                let result = self.value_type(ty);
                let out = (*ty != mir::Type::Unit).then(|| self.new_temp(result));
                self.emit(Operation::Host {
                    out,
                    import,
                    arguments,
                });
                return Ok(out.map_or_else(|| self.unit_value(), lir::Value::Temp));
            }
            mir::CallTarget::Direct(mir::Callee::User(id)) => self.target.projection.bodies[&id],
            mir::CallTarget::Direct(mir::Callee::Monomorphized(id)) => {
                self.target.projection.bodies[&self.module.meta.instances[id].function]
            }
            mir::CallTarget::Direct(mir::Callee::External(id)) => {
                self.target.projection.external[&id]
            }
            mir::CallTarget::NativePointer { .. }
            | mir::CallTarget::Virtual { .. }
            | mir::CallTarget::Interface { .. }
            | mir::CallTarget::Closure { .. }
            | mir::CallTarget::FunctionBridge { .. } => return self.dispatch_call(call, ty),
            _ => return Err(Invalid("call has no Wasm destination")),
        };
        let arguments = call
            .operands()
            .map(|arg| self.lower_expr(arg))
            .collect::<StorageResult<_>>()?;
        let ty = self.value_type(ty);
        let out = (!components(&ty).map_err(Invalid)?.is_empty()).then(|| self.new_temp(ty));
        self.emit(Operation::Call {
            out,
            target,
            arguments,
        });
        Ok(match out {
            Some(id) => lir::Value::Temp(id),
            None => self.unit_value(),
        })
    }

    fn dispatch_call(&mut self, call: &mir::Call, ty: &M) -> StorageResult<Value> {
        use lir::wasm::DispatchView as View;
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
        let plan = |ty: &M| projection.plan(self.module, ty);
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
