use super::*;

impl<'a, T> FunctionLowerer<'a, T>
where
    Self: Operations<'a>,
{
    pub(super) fn lower_pointer_offset(
        &mut self,
        offset: &mir::Expr,
        subtract: bool,
    ) -> StorageResult<lir::Value> {
        let valid = match offset.ty {
            mir::Type::Integer(mir::IntegerKind::SIGNED_64) => true,
            mir::Type::MachineScalar(mir::MachineScalarKind::PointerElementOffset) => !subtract,
            _ => false,
        };
        assert!(
            valid,
            "pointer offset requires Long or an additive PointerElementOffset"
        );
        self.lower_expr(offset)
    }

    pub(in crate::function) fn logical_zst_value(
        &mut self,
        ty: &mir::Type,
        representation: lir::ZeroSizedValue,
    ) -> lir::Value {
        let out = self.new_temp(representation.storage_type().clone());
        let value =
            lir::LogicalZstValue::new(exact_type_record(self.module, ty).id(), representation);
        self.push(lir::Instruction::MakeZstValue { out, value });
        lir::Value::Temp(out)
    }

    pub(in crate::function) fn offset_pointer(
        &mut self,
        pointer: lir::Value,
        pointee: &mir::Type,
        offset: lir::Value,
        subtract: bool,
    ) -> StorageResult<lir::Value> {
        match self.pointer_storage(pointee)? {
            lir::StorageLayout::ZeroSized(_) => Ok(pointer),
            lir::StorageLayout::NonZero(pointee) => {
                let out = self.new_temp(lir::RAW_PTR);
                self.push(lir::Instruction::PtrOffset {
                    out,
                    pointer,
                    element_offset: offset,
                    element_size: pointee.bytes().layout().size(),
                    subtract,
                });
                Ok(lir::Value::Temp(out))
            }
        }
    }
}

impl FunctionLowerer<'_> {
    pub(in crate::function) fn pointer_storage(
        &mut self,
        pointee: &mir::Type,
    ) -> StorageResult<lir::StorageLayout<lir::RawPointee>> {
        let storage = self.value_type(pointee);
        Ok(
            match crate::storage::bytes(
                self.target.projection.context,
                storage,
                self.target.projection.structs,
                self.target.projection.enums,
            )? {
                lir::StorageLayout::ZeroSized(z) => lir::StorageLayout::ZeroSized(z),
                lir::StorageLayout::NonZero(bytes) => {
                    lir::StorageLayout::NonZero(lir::RawPointee::Native(bytes))
                }
            },
        )
    }
}
