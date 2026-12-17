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

    fn allocate(&mut self, heap: HeapTypeId) -> Value {
        let out = self.new_temp(reference(heap));
        self.emit(Operation::StructNew { out, heap });
        Value::Temp(out)
    }

    pub(super) fn boxed(&mut self, operand: &mir::Expr, ty: &M) -> StorageResult<Value> {
        let value = self.lower_expr(operand)?;
        let owner = self.target.projection.box_type(self.module, &operand.ty)?;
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
        let owner = self.target.projection.box_type(self.module, ty)?;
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
