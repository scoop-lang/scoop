//! Bind logical operands to the selected ABI, including empty argument ranges.
use super::*;

impl Writer<'_> {
    pub(super) fn call_arguments<H>(
        &mut self,
        arguments: &[Value],
        plans: &[ValuePlan<H>],
    ) -> Result<(), Error> {
        if arguments.len() != plans.len() {
            return Err(Error::InvalidSignature("logical call arity"));
        }
        for (&argument, plan) in arguments.iter().zip(plans) {
            self.value(argument)?;
            self.convert(plan.conversion);
        }
        Ok(())
    }

    pub(super) fn direct_call(&mut self, key: BodyRef, arguments: &[Value]) -> Result<(), Error> {
        let callable = self
            .interface
            .definitions
            .get(&key)
            .map(|d| &d.callable)
            .or_else(|| self.interface.imports.get(&key))
            .ok_or(Error::MissingFunction(key))?;
        self.call_arguments(arguments, &callable.abi.parameters)?;
        self.code.push(Fragment::Call(key));
        Ok(())
    }

    pub(super) fn dispatch(
        &mut self,
        view: DispatchView,
        slot: u32,
        receiver: Value,
        arguments: &[Value],
        signature: &CallAbi,
    ) -> Result<(), Error> {
        let range = self
            .slots(receiver)
            .ok_or_else(|| Error::InvalidBody("missing receiver".into()))?;
        let table = matches!(view, DispatchView::Interface(_));
        if range.len() != 1 + usize::from(table) {
            return Err(Error::InvalidSignature("dynamic receiver width"));
        }
        let (_, parameters) = signature
            .parameters
            .split_first()
            .ok_or(Error::InvalidSignature("missing receiver parameter"))?;
        self.get(range.start..range.start + 1);
        self.call_arguments(arguments, parameters)?;
        if table {
            self.get(range.start + 1..range.end);
        } else {
            let MemberType::Ref(r) = self.types[range.start as usize] else {
                return Err(Error::InvalidSignature("expected reference receiver"));
            };
            self.get(range);
            self.code.push(Fragment::ClassIndex(r.heap));
        }
        let view = view.map(|id| self.info.heap[id].exact.into());
        self.code.push(Fragment::Dispatch {
            view,
            slot,
            signature: Box::new(self.info.member_abi(signature)),
        });
        Ok(())
    }
}

impl Writer<'_> {
    /// Reverse the same C transfers as a call. The hidden destination
    /// stays under the internal multi-value results until the final store.
    pub(super) fn c_entry(&mut self, entry: &CEntry) -> Result<(), Error> {
        let plan = &entry.plan;
        for parameter in &plan.abi.parameters {
            for &ty in &parameter.components {
                self.types.push(self.info.member_type(ty));
            }
        }
        self.parameter_count = index(self.types.len())?;
        if let CEntryKind::Callback {
            context_index,
            result,
        } = &entry.kind
        {
            return self.callback_entry(entry, *context_index, result);
        }
        let indirect = matches!(plan.result, Some(CTransfer::Indirect { .. }));
        if indirect {
            self.op(Op::LocalGet(0));
        }
        self.incoming(plan, indirect, None)?;
        self.code
            .push(Fragment::Call(self.function.execution.body.into()));
        if let Some(result) = &plan.result {
            if let CTransfer::Indirect { fields, .. } = result {
                self.memory(fields, 0, true)?;
            } else {
                self.c_scalar(result, true);
            }
        }
        Ok(())
    }

    fn incoming(
        &mut self,
        plan: &CCallPlan,
        indirect: bool,
        skip: Option<u32>,
    ) -> Result<(), Error> {
        for (i, transfer) in plan.parameters.iter().enumerate() {
            let slot = index(i + usize::from(indirect))?;
            if Some(slot) == skip {
                continue;
            }
            self.op(Op::LocalGet(slot));
            if let CTransfer::Indirect { fields, .. } = transfer {
                self.memory(fields, 0, false)?;
            } else {
                self.c_scalar(transfer, false);
            }
        }
        Ok(())
    }

    // Use the caller's hidden destination directly for structs. A direct
    // scalar needs one aligned stack slot until the managed adapter returns.
    fn callback_entry(
        &mut self,
        entry: &CEntry,
        context_index: u32,
        result: &LinearLayout,
    ) -> Result<(), Error> {
        let plan = &entry.plan;
        let indirect = matches!(plan.result, Some(CTransfer::Indirect { .. }));
        let slot = context_index + u32::from(indirect);
        let spill = plan.result.is_some() && !indirect;
        let destination = |writer: &mut Self| {
            if indirect {
                writer.op(Op::LocalGet(0));
            } else {
                writer.code.push(Fragment::StackAddress);
            }
        };
        if spill {
            self.reserve_frame(16);
        }
        if plan.result.is_some() {
            destination(self);
            self.op(Op::I32Const(0));
            self.op(Op::I32Const(result.geometry.size() as i32));
            self.op(Op::MemoryFill(0));
        }
        self.code.push(Fragment::FunctionAddress(entry.body.into()));
        self.op(Op::LocalGet(slot));
        self.code.push(Fragment::Callback(CallbackOp::Enter));
        self.op(Op::If(enc::BlockType::Empty));
        self.op(Op::LocalGet(slot));
        for (param, op) in [CallbackOp::Closure, CallbackOp::Snapshot]
            .into_iter()
            .enumerate()
        {
            self.op(Op::LocalGet(slot));
            self.code.push(Fragment::Callback(op));
            let [Component::Ref(ty)] = self.function.execution.signature.parameters[param]
                .components
                .as_slice()
            else {
                return Err(Error::InvalidSignature("managed callback parameter"));
            };
            let heap = self.info.heap[ty.heap].exact.into();
            self.code.push(if ty.nullable {
                Fragment::CastNullable(heap)
            } else {
                Fragment::Cast(heap)
            });
        }
        destination(self);
        self.incoming(plan, indirect, Some(slot))?;
        self.code
            .push(Fragment::Call(self.function.execution.body.into()));
        self.code.push(Fragment::Callback(CallbackOp::Leave));
        self.op(Op::End);
        if spill {
            destination(self);
            self.memory(&result.fields, 0, false)?;
            self.c_scalar(plan.result.as_ref().expect("direct result"), true);
            self.release_frame(16);
        }
        Ok(())
    }

    fn c_address(&mut self, plan: &CCallPlan, offset: u32) -> Result<(), Error> {
        let base = self
            .function
            .execution
            .frame_size
            .checked_sub(plan.frame_size)
            .ok_or(Error::InvalidSignature("missing C call frame"))?;
        self.code.push(Fragment::StackAddress);
        self.op(Op::I32Const(
            base.checked_add(offset).ok_or(Error::IndexOverflow)? as i32,
        ));
        self.op(Op::I32Add);
        Ok(())
    }

    fn c_scalar(&mut self, transfer: &CTransfer, to_c: bool) {
        match transfer {
            CTransfer::Scalar(conversion) => self.convert(*conversion),
            CTransfer::Boolean => {
                self.op(Op::I32Eqz);
                self.op(Op::I32Eqz);
            }
            CTransfer::FloatBits => self.op(if to_c {
                Op::F32ReinterpretI32
            } else {
                Op::I32ReinterpretF32
            }),
            CTransfer::DoubleBits => self.op(if to_c {
                Op::F64ReinterpretI64
            } else {
                Op::I64ReinterpretF64
            }),
            CTransfer::Indirect { .. } => unreachable!("record copied through linear storage"),
        }
    }

    pub(super) fn c_arguments(
        &mut self,
        plan: &CCallPlan,
        arguments: &[Value],
    ) -> Result<(), Error> {
        if arguments.len() != plan.parameters.len() {
            return Err(Error::InvalidSignature("C call arity"));
        }
        if let Some(CTransfer::Indirect { offset, .. }) = plan.result {
            self.c_address(plan, offset)?;
        }
        for (&value, transfer) in arguments.iter().zip(&plan.parameters) {
            if let CTransfer::Indirect { offset, fields } = transfer {
                self.c_address(plan, *offset)?;
                self.value(value)?;
                self.memory(fields, 0, true)?;
                self.c_address(plan, *offset)?;
            } else {
                self.value(value)?;
                self.c_scalar(transfer, true);
            }
        }
        Ok(())
    }

    pub(super) fn c_result(&mut self, plan: &CCallPlan) -> Result<(), Error> {
        if let Some(transfer) = &plan.result {
            if let CTransfer::Indirect { offset, fields } = transfer {
                self.c_address(plan, *offset)?;
                self.memory(fields, 0, false)?;
            } else {
                self.c_scalar(transfer, false);
            }
        }
        Ok(())
    }
}
