//! Per-instance current task and immutable, shared binding lists.
use super::*;
use lir::{Instruction as I, LirType as T, Value, wasm::HeapTypeId};
use mir::{ContextKey, ContextStorageRole as Role, Type as M};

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
}

impl<'a> task_context::ContextOps for FunctionLowerer<'a, Wasm<'a>> {
    fn ensure_context(&mut self) -> StorageResult<Value> {
        Ok(self.ensure_task())
    }
    fn current_task_field(&mut self, index: u32) -> StorageResult<Value> {
        let task = self.context_current();
        Ok(self.task_field(task, index))
    }
    fn execution(&mut self, task: Value) -> Value {
        self.task_field(task, 1)
    }
    fn lookup_binding(&mut self, key: ContextKey) -> StorageResult<Value> {
        let node = self.context_heap(Role::Node);
        let head = self.current_task_field(0)?;
        let out = self.new_temp(self.context_type(Role::Binding));
        self.emit(Operation::Lookup {
            out,
            head,
            node,
            key,
        });
        Ok(Value::Temp(out))
    }
    fn push_binding(&mut self, key: ContextKey, value: Value) -> StorageResult<(Value, Value)> {
        let node = self.context_heap(Role::Node);
        let task = self.ensure_task();
        let head = self.task_field(task, 0);
        let out = self.new_temp(self.context_type(Role::Node));
        self.emit(Operation::StructNew { out, heap: node });
        let binding = Value::Temp(out);
        self.put_context(node, binding, 0, head);
        self.put_context(node, binding, 1, Value::ContextKeyCell(key));
        self.put_context(node, binding, 2, value);
        self.restore_binding(task, binding);
        Ok((task, head))
    }
    fn restore_binding(&mut self, task: Value, root: Value) {
        self.put_context(self.context_heap(Role::Task), task, 0, root);
    }
    fn fork_context(&mut self, root: Value, execution: Option<Value>) -> StorageResult<Value> {
        let task_type = self.context_heap(Role::Task);
        let out = self.new_temp(self.context_type(Role::Task));
        let task = Value::Temp(out);
        if let Some(execution) = execution {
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
        Ok(task)
    }
    fn binding_present(&mut self, value: Value) -> Value {
        let out = self.new_temp(T::I1);
        self.emit(Operation::IsPresent { out, value });
        Value::Temp(out)
    }
    fn unwrap_binding(&mut self, value: Value, ty: &M) -> StorageResult<Value> {
        let nonnull = self.cast(value, self.target.projection.heap_id(self.module, &M::Any));
        self.convert_reference(nonnull, ty)
    }
}
