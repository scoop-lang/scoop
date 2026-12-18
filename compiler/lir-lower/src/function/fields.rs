//! Resolve the logical receiver and evaluate operands once in source order.
use super::*;
use lir::Value;

pub(super) struct ObjectField<'t> {
    pub class: mir::ClassId,
    pub index: u32,
    pub ty: &'t mir::Type,
    pub object: Value,
}

pub(super) trait Fields {
    fn member(
        &mut self,
        aggregate: Value,
        owner: &mir::Type,
        index: u32,
        ty: &mir::Type,
    ) -> StorageResult<Value>;
    fn read_field(
        &mut self,
        field: ObjectField<'_>,
        atomic: Option<lir::MachineScalarKind>,
    ) -> StorageResult<Value>;
    fn write_field(
        &mut self,
        field: ObjectField<'_>,
        atomic: Option<lir::MachineScalarKind>,
        value: Value,
    ) -> StorageResult<()>;
    fn exchange_field(
        &mut self,
        field: ObjectField<'_>,
        kind: lir::MachineScalarKind,
        expected: Value,
        replacement: Value,
    ) -> StorageResult<Value>;
}

impl<'a, T> FunctionLowerer<'a, T>
where
    Self: Operations<'a>,
{
    pub(super) fn object_field<'t>(
        &mut self,
        object: &mir::Expr,
        index: u32,
        ty: &'t mir::Type,
    ) -> StorageResult<ObjectField<'t>> {
        let mir::Type::Class(class) = object.ty else {
            return Err(StorageLoweringError::InvalidRepresentation(
                "field operation requires a class receiver",
            ));
        };
        Ok(ObjectField {
            class,
            index,
            ty,
            object: self.lower_expr(object)?,
        })
    }
}

impl ObjectField<'_> {
    pub(super) fn state(
        &self,
        kind: mir::MachineScalarKind,
    ) -> StorageResult<lir::MachineScalarKind> {
        if !kind.is_atomic_state() {
            return Err(StorageLoweringError::InvalidRepresentation(
                "only coroutine state has atomic class storage",
            ));
        }
        if *self.ty != mir::Type::MachineScalar(kind) {
            return Err(StorageLoweringError::ClassFieldTypeMismatch {
                class: self.class,
                index: self.index,
            });
        }
        Ok(machine_scalar_kind(kind))
    }
}

impl Fields for FunctionLowerer<'_> {
    fn member(
        &mut self,
        aggregate: Value,
        owner: &mir::Type,
        index: u32,
        ty: &mir::Type,
    ) -> StorageResult<Value> {
        let c_layout = matches!(owner, mir::Type::Struct(id) if self.target.projection.structs[struct_def_id(*id)].is_c_layout());
        let out_ty = if c_layout {
            self.c_storage_type(ty)
        } else {
            self.value_type(ty)
        };
        let out = self.new_temp(out_ty);
        self.push(lir::Instruction::ExtractValue {
            out,
            aggregate,
            index,
        });
        let value = Value::Temp(out);
        Ok(if c_layout {
            self.restore_c_value(ty, value)
        } else {
            value
        })
    }
    fn read_field(
        &mut self,
        field: ObjectField<'_>,
        atomic: Option<lir::MachineScalarKind>,
    ) -> StorageResult<Value> {
        let ObjectField {
            class,
            index,
            ty,
            object,
        } = field;
        let offset = self
            .target
            .projection
            .class_layouts
            .field_offset(class, index, ty)?;
        if let Some(kind) = atomic {
            let out = self.new_temp(lir::LirType::MachineScalar(kind));
            self.push(lir::Instruction::MachineAtomicLoad {
                out,
                kind,
                object,
                offset,
            });
            Ok(Value::Temp(out))
        } else {
            self.load_heap_value(object, offset, ty)
        }
    }
    fn write_field(
        &mut self,
        field: ObjectField<'_>,
        atomic: Option<lir::MachineScalarKind>,
        value: Value,
    ) -> StorageResult<()> {
        let ObjectField {
            class,
            index,
            ty,
            object,
        } = field;
        let offset = self
            .target
            .projection
            .class_layouts
            .field_offset(class, index, ty)?;
        if let Some(kind) = atomic {
            self.push(lir::Instruction::MachineAtomicStore {
                kind,
                object,
                offset,
                value,
            });
            Ok(())
        } else {
            self.store_heap_value(object, offset, value, ty)
        }
    }
    fn exchange_field(
        &mut self,
        field: ObjectField<'_>,
        kind: lir::MachineScalarKind,
        expected: Value,
        replacement: Value,
    ) -> StorageResult<Value> {
        let ObjectField {
            class,
            index,
            ty,
            object,
        } = field;
        let offset = self
            .target
            .projection
            .class_layouts
            .field_offset(class, index, ty)?;
        let out = self.new_temp(lir::LirType::MachineScalar(kind));
        self.push(lir::Instruction::MachineAtomicCompareExchange {
            out,
            kind,
            object,
            offset,
            expected,
            replacement,
        });
        Ok(Value::Temp(out))
    }
}
