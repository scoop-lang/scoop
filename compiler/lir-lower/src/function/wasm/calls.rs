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
        let mir::CallTarget::Direct(callee) = call.target else {
            return self.dispatch_call(call, ty);
        };
        let target = match callee {
            mir::Callee::Runtime(
                op @ (R::InitializationEnter
                | R::InitializationFail
                | R::InitializationSucceed
                | R::InitializationFailure
                | R::InitializationCycleMessage),
            ) => return self.initialization(op, call, ty),
            mir::Callee::Runtime(R::ThrowablePrintStackTrace) => {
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
            mir::Callee::Runtime(
                op @ (R::StringConcat
                | R::StringByteAt
                | R::StringByteLength
                | R::StringCharacterAtByte
                | R::StringCompare),
            ) => {
                let args = self.lower_operands(&call.args)?;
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
            mir::Callee::Runtime(mir::RuntimeFn::PrepareThrowable { .. }) => {
                // Stack capture is disabled on this profile. Preserve the original object.
                let [exception] = call.args.as_slice() else {
                    return Err(Invalid("expected one throwable"));
                };
                return self.lower_expr(exception);
            }
            mir::Callee::Extern(id) => {
                let ext = &self.module.extern_functions[id];
                if matches!(ext.abi, mir::ExternAbi::C(_)) {
                    let (symbol, plan) = self.target.requests.c_call(self.target.plans, id)?;
                    self.target.c_frame = self.target.c_frame.max(plan.frame_size);
                    let arguments = self.lower_operands(&call.args)?;
                    let result = self.value_type(ty);
                    let out = self.new_temp(result);
                    self.emit(Operation::C {
                        out,
                        symbol,
                        arguments,
                    });
                    return Ok(Value::Temp(out));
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
                let arguments = self.lower_operands(&call.args)?;
                let result = self.value_type(ty);
                let out = self.new_temp(result);
                self.emit(Operation::Host {
                    out,
                    import,
                    arguments,
                });
                return Ok(Value::Temp(out));
            }
            mir::Callee::User(id) => self.target.projection.bodies[&id],
            mir::Callee::Monomorphized(id) => {
                self.target.projection.bodies[&self.module.meta.instances[id].function]
            }
            mir::Callee::External(id) => self.target.projection.external[&id],
            _ => return Err(Invalid("call has no Wasm destination")),
        };
        let arguments = self.lower_operands(&call.args)?;
        let ty = self.value_type(ty);
        let out = self.new_temp(ty);
        self.emit(Operation::Call {
            out,
            target,
            arguments,
        });
        Ok(Value::Temp(out))
    }

    fn dispatch_call(&mut self, call: &mir::Call, ty: &M) -> StorageResult<Value> {
        use abi::logical::Dispatch;
        use lir::wasm::DispatchView as View;
        let projection = self.target.projection;
        let (site, receiver, arguments) = self.dispatch_operands(call, &projection.interfaces)?;
        let heap = |ty| projection.heap_id(self.module, ty);
        let out = self.new_temp(projection.ty(self.module, ty));
        let (view, slot) = match site {
            Dispatch::Pointer(id, _) => {
                let signature = self.target.requests.pointer(self.target.plans, id)?;
                self.target.c_frame = self.target.c_frame.max(signature.frame_size);
                self.emit(Operation::Indirect {
                    out,
                    receiver,
                    arguments,
                    signature,
                });
                return Ok(Value::Temp(out));
            }
            Dispatch::Virtual { owner, slot, .. } => (View::Virtual(heap(owner)), slot),
            Dispatch::Interface {
                interface, slot, ..
            } => (View::Interface(heap(&M::Interface(interface))), slot),
            Dispatch::Closure(id) | Dispatch::Bridge(id) => {
                (View::Closure(heap(&M::Function(id))), 0)
            }
        };
        let key = site.request(self.module, &call.args, ty);
        let signature = self.target.requests.dynamic(self.target.plans, &key)?;
        self.emit(Operation::Dispatch {
            out,
            view,
            slot,
            receiver,
            arguments,
            signature,
        });
        Ok(Value::Temp(out))
    }
}
