use super::*;

const NULL_CONTEXT: lir::Value = lir::Value::NullPointer(lir::PointerKind::Managed);

use lir::Value;
use mir::{ContextKey, ContextStorageRole as Role, Type as M};

pub(super) trait ContextOps {
    fn ensure_context(&mut self) -> StorageResult<Value>;
    fn lookup_binding(&mut self, key: ContextKey) -> StorageResult<Value>;
    fn push_binding(&mut self, key: ContextKey, value: Value) -> StorageResult<(Value, Value)>;
    fn restore_binding(&mut self, task: Value, root: Value);
    fn current_task_field(&mut self, index: u32) -> StorageResult<Value>;
    fn execution(&mut self, task: Value) -> Value;
    fn fork_context(&mut self, root: Value, execution: Option<Value>) -> StorageResult<Value>;
    fn binding_present(&mut self, value: Value) -> Value;
    fn unwrap_binding(&mut self, value: Value, ty: &M) -> StorageResult<Value>;
}

impl<'a, T> FunctionLowerer<'a, T>
where
    Self: Operations<'a>,
{
    pub(super) fn lower_context_operation(
        &mut self,
        op: &mir::ContextOperation<mir::Expr>,
        ty: &M,
    ) -> StorageResult<Value> {
        use mir::ContextOperation as C;
        let context = |this: &Self, role| M::Context(this.context_storage(role));
        Ok(match op {
            C::TryGet { key } => self.lookup_binding(*key)?,
            C::Push { key, value } => {
                let input = self.lower_expr(value)?;
                let value = self.reference_object(input, &value.ty);
                let (task, root) = self.push_binding(*key, value)?;
                self.make_aggregate(ty, vec![task, root])
            }
            C::Restore { mark } => {
                let value = self.lower_expr(mark)?;
                let task = self.member(value, &mark.ty, 0, &context(self, Role::Task))?;
                let root = self.member(value, &mark.ty, 1, &context(self, Role::Node))?;
                self.restore_binding(task, root);
                self.unit_value()
            }
            C::Current => self.context_current(),
            C::Snapshot => self.current_task_field(0)?,
            C::CurrentExecution => self.current_task_field(1)?,
            C::Execution { task } => {
                let task = self.lower_expr(task)?;
                self.execution(task)
            }
            C::Fork { root, execution } => {
                let root = self.lower_expr(root)?;
                let execution = if let Some(expr) = execution {
                    let value = self.lower_expr(expr)?;
                    Some(self.reference_object(value, &expr.ty))
                } else {
                    None
                };
                self.fork_context(root, execution)?
            }
            C::Enter { task } => {
                let task = self.lower_expr(task)?;
                let previous = self.context_current();
                self.push(lir::Instruction::TaskContextStore { value: task });
                self.make_aggregate(ty, vec![previous])
            }
            C::Leave { guard } => {
                let guard_value = self.lower_expr(guard)?;
                let value = self.member(guard_value, &guard.ty, 0, &context(self, Role::Task))?;
                self.push(lir::Instruction::TaskContextStore { value });
                self.unit_value()
            }
            C::IsPresent { binding } => {
                let value = self.lower_expr(binding)?;
                self.binding_present(value)
            }
            C::UnwrapBinding { binding } => {
                let value = self.lower_expr(binding)?;
                self.unwrap_binding(value, ty)?
            }
            C::EnsureRoot => self.ensure_context()?,
        })
    }
}

impl ContextOps for FunctionLowerer<'_> {
    fn lookup_binding(&mut self, key: ContextKey) -> StorageResult<Value> {
        self.emit_plain_call(
            LoweredCallDestination::no_gc_runtime(lir::NoGcRuntimeFunction::ContextTryGet),
            vec![Value::ContextKeyCell(key)],
        )
    }
    fn push_binding(&mut self, key: ContextKey, value: Value) -> StorageResult<(Value, Value)> {
        // An empty callback has no task until its first binding. Retain the
        // installed task across the allocation, which may move it.
        let current = self.context_current();
        let task = self.context_if(current, lir::BinOp::Eq, current, Self::ensure_context)?;
        let descriptor = self.context_descriptor(Role::Node);
        let root = self.emit_plain_call(
            LoweredCallDestination::managed_runtime(lir::ManagedRuntimeFunction::ContextPush),
            vec![Value::ContextKeyCell(key), value, descriptor],
        )?;
        Ok((task, root))
    }
    fn restore_binding(&mut self, task: Value, root: Value) {
        let storage = self.context_storage(Role::Task);
        let (fields, _, _) = context_object_shape(self.target.projection.context, storage);
        self.store_at_offset(task, fields[0].offset, root, lir::MANAGED_PTR);
    }
    fn execution(&mut self, task: Value) -> Value {
        let storage = self.context_storage(Role::Task);
        let (fields, _, _) = context_object_shape(self.target.projection.context, storage);
        Value::Temp(self.load_at_offset(task, fields[1].offset, lir::MANAGED_PTR))
    }
    fn fork_context(&mut self, root: Value, execution: Option<Value>) -> StorageResult<Value> {
        if let Some(execution) = execution {
            self.allocate_task(root, execution)
        } else {
            // Enter still installs null to hide the caller's task.
            self.context_if(root, lir::BinOp::Ne, NULL_CONTEXT, |this| {
                this.allocate_task(root, NULL_CONTEXT)
            })
        }
    }
    fn binding_present(&mut self, value: Value) -> Value {
        self.context_test(value, lir::BinOp::Ne)
    }
    fn unwrap_binding(&mut self, value: Value, ty: &M) -> StorageResult<Value> {
        self.restore_reference_value(value, ty)
    }
    fn ensure_context(&mut self) -> StorageResult<lir::Value> {
        let descriptor = self.context_descriptor(mir::ContextStorageRole::Task);
        self.emit_plain_call(
            LoweredCallDestination::managed_runtime(lir::ManagedRuntimeFunction::ContextEnsureRoot),
            vec![descriptor],
        )
    }

    fn current_task_field(&mut self, index: u32) -> StorageResult<lir::Value> {
        let task = self.context_current();
        self.context_if(task, lir::BinOp::Ne, NULL_CONTEXT, |this| {
            let storage = this.context_storage(mir::ContextStorageRole::Task);
            let (fields, _, _) = context_object_shape(this.target.projection.context, storage);
            let value = this.load_at_offset(task, fields[index as usize].offset, lir::MANAGED_PTR);
            Ok(lir::Value::Temp(value))
        })
    }
}

impl FunctionLowerer<'_> {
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
}
