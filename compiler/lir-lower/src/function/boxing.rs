use super::*;

mod loops;
pub(super) use loops::LoopBoxes;

impl FunctionLowerer<'_> {
    pub(super) fn lower_box(
        &mut self,
        operand: &mir::Expr,
        result_type: &mir::Type,
    ) -> StorageResult<lir::Value> {
        let value = self.lower_expr(operand)?;
        let descriptor = self
            .target
            .projection
            .type_descriptors
            .for_boxed_type(&operand.ty);
        let object = if let Some(slot) = self.target.loop_boxes.get(operand, &descriptor) {
            let missing = self.new_temp(lir::LirType::I1);
            self.push(lir::Instruction::BinOp {
                out: missing,
                op: lir::BinOp::Eq,
                lhs: lir::Value::Local(slot),
                rhs: lir::Value::NullPointer(lir::PointerKind::Managed),
            });
            let allocate = self.new_block("box.allocate");
            let ready = self.new_block("box.ready");
            self.seal(lir::Terminator::CondBr {
                loop_unroll: None,
                weights: None,
                cond: lir::Value::Temp(missing),
                then_block: allocate,
                else_block: ready,
            });
            self.enter(allocate);
            let object = self.allocate_box(descriptor, value)?;
            self.push(lir::Instruction::Store {
                local: slot,
                value: object,
            });
            self.seal(lir::Terminator::Br(ready));
            self.enter(ready);
            lir::Value::Local(slot)
        } else {
            self.allocate_box(descriptor, value)?
        };
        if let mir::Type::Interface(interface) = result_type {
            let class = self
                .module
                .meta
                .boxed_types
                .iter()
                .find(|boxed| boxed.payload() == &operand.ty)
                .expect("a boxed expression has its materialized class")
                .class();
            let table = self.interface_table(object, *interface, Some(class))?;
            Ok(self.make_aggregate(result_type, vec![object, table]))
        } else {
            Ok(object)
        }
    }

    fn allocate_box(
        &mut self,
        descriptor: lir::BoxedValueDescriptor,
        value: lir::Value,
    ) -> StorageResult<lir::Value> {
        let payload = match descriptor {
            lir::BoxedValueDescriptor::ZeroSized(descriptor) => {
                lir::BoxPayload::ZeroSized(descriptor)
            }
            lir::BoxedValueDescriptor::NonZero(descriptor) => {
                let local = self.box_value_local(descriptor.value().clone());
                self.push(lir::Instruction::Store { local, value });
                lir::BoxPayload::NonZero(descriptor.bind_place(&self.locals, local)?)
            }
        };
        let out = self.new_temp(lir::MANAGED_PTR);
        let safepoint = self.new_safepoint(lir::SafepointSiteRole::ManagedCall);
        self.push(lir::Instruction::BoxValue {
            out,
            payload,
            safepoint,
            live: lir::StatepointLiveSet::default(),
        });
        Ok(lir::Value::Temp(out))
    }

    pub(super) fn lower_unbox(
        &mut self,
        operand: &mir::Expr,
        ty: &mir::Type,
    ) -> StorageResult<lir::Value> {
        let object = self.lower_expr(operand)?;
        let object = self.reference_object(object, &operand.ty);
        let descriptor = self.target.projection.type_descriptors.for_boxed_type(ty);
        let (result, value) = match descriptor {
            lir::BoxedValueDescriptor::ZeroSized(descriptor) => {
                let out = self.new_temp(descriptor.value().representation().storage_type().clone());
                (
                    lir::UnboxResult::ZeroSized { descriptor, out },
                    lir::Value::Temp(out),
                )
            }
            lir::BoxedValueDescriptor::NonZero(descriptor) => {
                let local = self.box_value_local(descriptor.value().clone());
                let place = descriptor.bind_place(&self.locals, local)?;
                (lir::UnboxResult::NonZero(place), lir::Value::Local(local))
            }
        };
        self.push(lir::Instruction::UnboxValue { object, result });
        Ok(value)
    }

    fn box_value_local(&mut self, value: lir::NativeValue) -> lir::LocalId {
        self.target.hidden_count += 1;
        self.locals.alloc(lir::Local::new(
            format!("$box.{}", self.target.hidden_count),
            lir::LocalStorage::NonZero(value),
        ))
    }
}
