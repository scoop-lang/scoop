use super::*;

const NULL_CONTEXT: lir::Value = lir::Value::NullPointer(lir::PointerKind::Managed);

impl FunctionLowerer<'_> {
    pub(super) fn lower_context_operation(
        &mut self,
        operation: &mir::ContextOperation<mir::Expr>,
        ty: &mir::Type,
    ) -> StorageResult<lir::Value> {
        use lir::{ManagedRuntimeFunction as Managed, NoGcRuntimeFunction as Leaf};
        use mir::ContextOperation as Op;
        let managed = LoweredCallDestination::managed_runtime;
        let leaf = LoweredCallDestination::no_gc_runtime;
        match operation {
            Op::TryGet { key } => self.emit_plain_call(
                leaf(Leaf::ContextTryGet),
                vec![lir::Value::ContextKeyCell(*key)],
            ),
            Op::Push { key, value } => {
                let lowered = self.lower_expr(value)?;
                let value = self.reference_object(lowered, &value.ty);
                // An empty callback has no task until its first binding. The
                // mark must name the installed task, even if allocation moves it.
                let current = self.context_current();
                let task =
                    self.context_if(current, lir::BinOp::Eq, current, Self::ensure_context)?;
                let descriptor = self.context_descriptor(mir::ContextStorageRole::Node);
                let root = self.emit_plain_call(
                    managed(Managed::ContextPush),
                    vec![lir::Value::ContextKeyCell(*key), value, descriptor],
                )?;
                Ok(self.make_aggregate(ty, vec![task, root]))
            }
            Op::Restore { mark } => {
                let mark = self.lower_expr(mark)?;
                let task = self.context_field(mark, 0);
                let root = self.context_field(mark, 1);
                let storage = self.context_storage(mir::ContextStorageRole::Task);
                let (fields, _, _) = context_object_shape(self.target.projection.context, storage);
                self.store_at_offset(task, fields[0].offset, root, lir::MANAGED_PTR);
                Ok(self.unit_value())
            }
            Op::Current => Ok(self.context_current()),
            Op::Snapshot => self.context_current_field(0),
            Op::CurrentExecution => self.context_current_field(1),
            Op::Execution { task } => {
                let task = self.lower_expr(task)?;
                let storage = self.context_storage(mir::ContextStorageRole::Task);
                let (fields, _, _) = context_object_shape(self.target.projection.context, storage);
                let value = self.load_at_offset(task, fields[1].offset, lir::MANAGED_PTR);
                Ok(lir::Value::Temp(value))
            }
            Op::Fork { root, execution } => {
                let root = self.lower_expr(root)?;
                if let Some(execution) = execution {
                    let lowered = self.lower_expr(execution)?;
                    let execution = self.reference_object(lowered, &execution.ty);
                    self.allocate_task(root, execution)
                } else {
                    // Enter still installs null to hide the caller's task.
                    self.context_if(root, lir::BinOp::Ne, NULL_CONTEXT, |this| {
                        this.allocate_task(root, NULL_CONTEXT)
                    })
                }
            }
            Op::Enter { task } => {
                let task = self.lower_expr(task)?;
                Ok(self.install_context(task, ty))
            }
            Op::Leave { guard } => {
                let guard = self.lower_expr(guard)?;
                let previous = self.context_field(guard, 0);
                self.push(lir::Instruction::TaskContextStore { value: previous });
                Ok(self.unit_value())
            }
            Op::IsPresent { binding } => {
                let binding = self.lower_expr(binding)?;
                Ok(self.context_test(binding, lir::BinOp::Ne))
            }
            Op::UnwrapBinding { binding } => {
                let object = self.lower_expr(binding)?;
                self.restore_reference_value(object, ty)
            }
            Op::EnsureRoot => self.ensure_context(),
        }
    }

    fn ensure_context(&mut self) -> StorageResult<lir::Value> {
        let descriptor = self.context_descriptor(mir::ContextStorageRole::Task);
        self.emit_plain_call(
            LoweredCallDestination::managed_runtime(lir::ManagedRuntimeFunction::ContextEnsureRoot),
            vec![descriptor],
        )
    }

    fn allocate_task(
        &mut self,
        root: lir::Value,
        execution: lir::Value,
    ) -> StorageResult<lir::Value> {
        let storage = self.context_storage(mir::ContextStorageRole::Task);
        let (fields, size, _) = context_object_shape(self.target.projection.context, storage);
        let task = self.emit_plain_call(
            LoweredCallDestination::managed_runtime(lir::ManagedRuntimeFunction::Alloc),
            vec![
                self.td_ref(&mir::Type::Context(storage)),
                lir::Value::MachineScalar(lir::MachineScalarValue::ByteSize(size)),
            ],
        )?;
        // Keep both references live through allocation so the root plan
        // restores them before these heap writes if allocation moves them.
        self.store_at_offset(task, fields[0].offset, root, lir::MANAGED_PTR);
        self.store_at_offset(task, fields[1].offset, execution, lir::MANAGED_PTR);
        Ok(task)
    }

    fn context_current_field(&mut self, index: usize) -> StorageResult<lir::Value> {
        let task = self.context_current();
        self.context_if(task, lir::BinOp::Ne, NULL_CONTEXT, |this| {
            let storage = this.context_storage(mir::ContextStorageRole::Task);
            let (fields, _, _) = context_object_shape(this.target.projection.context, storage);
            let value = this.load_at_offset(task, fields[index].offset, lir::MANAGED_PTR);
            Ok(lir::Value::Temp(value))
        })
    }

    fn context_test(&mut self, value: lir::Value, op: lir::BinOp) -> lir::Value {
        let out = self.new_temp(lir::LirType::I1);
        self.push(lir::Instruction::BinOp {
            out,
            op,
            lhs: value,
            rhs: NULL_CONTEXT,
        });
        lir::Value::Temp(out)
    }

    // Only execute the heap access or managed call on the selected path.
    fn context_if(
        &mut self,
        input: lir::Value,
        test: lir::BinOp,
        fallback: lir::Value,
        compute: impl FnOnce(&mut Self) -> StorageResult<lir::Value>,
    ) -> StorageResult<lir::Value> {
        let result = self.new_hidden_local(lir::MANAGED_PTR)?;
        self.push(lir::Instruction::Store {
            local: result,
            value: fallback,
        });
        let cond = self.context_test(input, test);
        let evaluate = self.new_block("context_evaluate");
        let done = self.new_block("context_result");
        self.seal(lir::Terminator::CondBr {
            loop_unroll: None,
            weights: None,
            cond,
            then_block: evaluate,
            else_block: done,
        });
        self.enter(evaluate);
        let value = compute(self)?;
        self.push(lir::Instruction::Store {
            local: result,
            value,
        });
        self.seal(lir::Terminator::Br(done));
        self.enter(done);
        Ok(lir::Value::Local(result))
    }

    fn context_descriptor(&self, role: mir::ContextStorageRole) -> lir::Value {
        self.td_ref(&mir::Type::Context(self.context_storage(role)))
    }

    fn context_field(&mut self, aggregate: lir::Value, index: u32) -> lir::Value {
        let out = self.new_temp(lir::MANAGED_PTR);
        self.push(lir::Instruction::ExtractValue {
            out,
            aggregate,
            index,
        });
        lir::Value::Temp(out)
    }
}

impl<'a, T> FunctionLowerer<'a, T>
where
    Self: Operations<'a>,
{
    pub(super) fn context_storage(&self, role: mir::ContextStorageRole) -> mir::ContextStorageType {
        self.module
            .meta
            .generated_exact_types
            .iter()
            .find_map(|entry| match entry.location() {
                mir::GeneratedExactTypeLocation::Context(storage) if storage.role == role => {
                    Some(storage)
                }
                _ => None,
            })
            .expect("the MIR input retains its core context support types")
    }

    pub(super) fn context_current(&mut self) -> lir::Value {
        let ty = self.value_type(&mir::Type::Context(
            self.context_storage(mir::ContextStorageRole::Task),
        ));
        let out = self.new_temp(ty);
        self.push(lir::Instruction::TaskContextLoad { out });
        lir::Value::Temp(out)
    }

    pub(super) fn install_context(&mut self, task: lir::Value, ty: &mir::Type) -> lir::Value {
        let previous = self.context_current();
        self.push(lir::Instruction::TaskContextStore { value: task });
        self.make_aggregate(ty, vec![previous])
    }
}
