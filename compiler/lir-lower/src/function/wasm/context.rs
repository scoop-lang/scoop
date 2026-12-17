//! Per-instance current task and immutable, shared binding lists.
use super::*;
use lir::{Instruction as I, LirType as T, Value, wasm::HeapTypeId};
use mir::{ContextOperation as C, ContextStorageRole as Role, Type as M};

impl<'a> FunctionLowerer<'a, Wasm<'a>> {
    fn context_type(&self, role: Role) -> T {
        self.target
            .projection
            .ty(self.module, &M::Context(self.context_storage(role)))
    }
    fn context_heap(&self, role: Role) -> HeapTypeId {
        self.target
            .projection
            .heap_id(self.module, &M::Context(self.context_storage(role)))
    }
    fn ensure_task(&mut self) -> Value {
        let task = self.context_heap(Role::Task);
        let current = self.context_current();
        let out = self.new_temp(self.context_type(Role::Task));
        self.emit(Operation::EnsureTask { out, task, current });
        let value = Value::Temp(out);
        self.push(I::TaskContextStore { value });
        value
    }
    fn task_field(&mut self, task: Value, index: u32) -> Value {
        let field = Field {
            owner: self.context_heap(Role::Task),
            index,
        };
        let out = self.new_temp(self.context_type(if index == 0 {
            Role::Node
        } else {
            Role::Binding
        }));
        self.emit(Operation::OptionalField {
            out,
            object: task,
            field,
        });
        Value::Temp(out)
    }
    fn put_context(&mut self, owner: HeapTypeId, object: Value, index: u32, value: Value) {
        self.emit(Operation::StructSet {
            object,
            field: Field { owner, index },
            value,
        });
    }
    pub(super) fn context(&mut self, op: &C<mir::Expr>, ty: &M) -> StorageResult<Value> {
        let task_type = self.context_heap(Role::Task);
        let node = self.context_heap(Role::Node);
        Ok(match op {
            C::Current => self.context_current(),
            C::EnsureRoot => self.ensure_task(),
            C::Snapshot | C::CurrentExecution => {
                let task = self.context_current();
                self.task_field(task, u32::from(matches!(op, C::CurrentExecution)))
            }
            C::Execution { task } => {
                let task = self.lower_expr(task)?;
                self.task_field(task, 1)
            }
            C::TryGet { key } => {
                let task = self.context_current();
                let head = self.task_field(task, 0);
                let out = self.new_temp(self.context_type(Role::Binding));
                self.emit(Operation::Lookup {
                    out,
                    head,
                    node,
                    key: *key,
                });
                Value::Temp(out)
            }
            C::Push { key, value } => {
                let input = self.lower_expr(value)?;
                let value = self.reference_object(input, &value.ty);
                let task = self.ensure_task();
                let head = self.task_field(task, 0);
                let out = self.new_temp(self.context_type(Role::Node));
                self.emit(Operation::StructNew { out, heap: node });
                let binding = Value::Temp(out);
                self.put_context(node, binding, 0, head);
                self.put_context(node, binding, 1, Value::ContextKeyCell(*key));
                self.put_context(node, binding, 2, value);
                self.put_context(task_type, task, 0, binding);
                self.make_aggregate(ty, vec![task, head])
            }
            C::Restore { mark } => {
                let value = self.lower_expr(mark)?;
                let task = self.project(self.context_type(Role::Task), value, 0);
                let head = self.project(self.context_type(Role::Node), value, 1);
                self.put_context(task_type, task, 0, head);
                self.unit_value()
            }
            C::Fork { root, execution } => {
                let root = self.lower_expr(root)?;
                let value = if let Some(execution) = execution {
                    let lowered = self.lower_expr(execution)?;
                    Some(self.reference_object(lowered, &execution.ty))
                } else {
                    None
                };
                let out = self.new_temp(self.context_type(Role::Task));
                let task = Value::Temp(out);
                if let Some(execution) = value {
                    self.emit(Operation::StructNew {
                        out,
                        heap: task_type,
                    });
                    self.put_context(task_type, task, 0, root);
                    self.put_context(task_type, task, 1, execution);
                } else {
                    self.emit(Operation::ForkTask {
                        out,
                        root,
                        task: task_type,
                    });
                }
                task
            }
            C::Enter { task } => {
                let task = self.lower_expr(task)?;
                self.install_context(task, ty)
            }
            C::Leave { guard } => {
                let previous = self.lower_expr(guard)?;
                let value = self.project(self.context_type(Role::Task), previous, 0);
                self.push(I::TaskContextStore { value });
                self.unit_value()
            }
            C::IsPresent { binding } => {
                let value = self.lower_expr(binding)?;
                let out = self.new_temp(T::I1);
                self.emit(Operation::IsPresent { out, value });
                Value::Temp(out)
            }
            C::UnwrapBinding { binding } => {
                let value = self.lower_expr(binding)?;
                let nonnull =
                    self.cast(value, self.target.projection.heap_id(self.module, &M::Any));
                self.convert_reference(nonnull, ty)?
            }
        })
    }
}
