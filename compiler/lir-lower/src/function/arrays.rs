use super::*;

impl<'a, T> FunctionLowerer<'a, T>
where
    Self: Operations<'a>,
{
    pub(super) fn lower_array_allocate(
        &mut self,
        ty: &mir::Type,
        array_type: &mir::ClassId,
        count: &mir::Expr,
    ) -> StorageResult<lir::Value> {
        let count = self.lower_expr(count)?;
        let out_ty = self.value_type(ty);
        let out = self.new_temp(out_ty);
        self.array(*array_type, lir::ArrayAction::AllocDynamic { out, count })?;
        Ok(lir::Value::Temp(out))
    }

    pub(super) fn lower_array_literal(
        &mut self,
        ty: &mir::Type,
        array_type: &mir::ClassId,
        elements: &[mir::Expr],
    ) -> StorageResult<lir::Value> {
        let elements: Vec<lir::Value> = elements
            .iter()
            .map(|element| self.lower_expr(element))
            .collect::<StorageResult<Vec<_>>>()?;
        let out_ty = self.value_type(ty);
        let out = self.new_temp(out_ty);
        self.array(*array_type, lir::ArrayAction::Alloc { out, elements })?;
        Ok(lir::Value::Temp(out))
    }

    pub(super) fn lower_array_assembly(
        &mut self,
        ty: &mir::Type,
        array_type: &mir::ClassId,
        parts: &[mir::ArrayAssemblyPart],
    ) -> StorageResult<lir::Value> {
        let parts = parts
            .iter()
            .map(|part| {
                Ok(match part {
                    mir::ArrayAssemblyPart::Element(value) => {
                        lir::ArrayAssemblyPart::Element(self.lower_expr(value)?)
                    }
                    mir::ArrayAssemblyPart::CopyArray(value) => {
                        lir::ArrayAssemblyPart::CopyArray(self.lower_expr(value)?)
                    }
                })
            })
            .collect::<StorageResult<Vec<_>>>()?;
        let out_ty = self.value_type(ty);
        let out = self.new_temp(out_ty);
        self.array(*array_type, lir::ArrayAction::Assembly { out, parts })?;
        Ok(lir::Value::Temp(out))
    }

    pub(super) fn lower_array_get(
        &mut self,
        ty: &mir::Type,
        array_type: &mir::ClassId,
        array: &mir::Expr,
        index: &mir::Expr,
    ) -> StorageResult<lir::Value> {
        let array = self.lower_expr(array)?;
        let index = self.lower_expr(index)?;
        let out_ty = self.value_type(ty);
        let out = self.new_temp(out_ty);
        self.array(*array_type, lir::ArrayAction::Get { out, array, index })?;
        Ok(lir::Value::Temp(out))
    }

    pub(super) fn lower_array_len(
        &mut self,
        ty: &mir::Type,
        array_type: &mir::ClassId,
        operand: &mir::Expr,
    ) -> StorageResult<lir::Value> {
        assert_eq!(
            *ty,
            mir::Type::Integer(mir::IntegerKind::SIGNED_64),
            "array length is canonical Long",
        );
        let operand = self.lower_expr(operand)?;
        let out = self.new_temp(lir::LirType::I64);
        self.array(*array_type, lir::ArrayAction::Len { out, operand })?;
        Ok(lir::Value::Temp(out))
    }

    pub(super) fn lower_array_clone(
        &mut self,
        ty: &mir::Type,
        source_type: &mir::ClassId,
        target_type: &mir::ClassId,
        operand: &mir::Expr,
    ) -> StorageResult<lir::Value> {
        let operand = self.lower_expr(operand)?;
        let out_ty = self.value_type(ty);
        let out = self.new_temp(out_ty);
        self.array(
            *target_type,
            lir::ArrayAction::Clone {
                out,
                operand,
                source_type: self.array_id(*source_type),
            },
        )?;
        Ok(lir::Value::Temp(out))
    }
}

impl FunctionLowerer<'_> {
    pub(super) fn native_array(
        &mut self,
        class: mir::ClassId,
        action: lir::ArrayAction<lir::ArrayTypeId>,
    ) {
        use lir::{
            ArrayAction as A, Instruction as I, SafepointSiteRole::ManagedCall,
            StatepointLiveSet as Live,
        };
        let array_type = self.array_type_id(class);
        let op = match action {
            A::Len { out, operand } => I::ArrayLen {
                out,
                operand,
                array_type,
            },
            A::Get { out, array, index } => I::ArrayGet {
                out,
                array,
                index,
                array_type,
            },
            A::Set {
                array,
                index,
                field,
                value,
            } => I::ArraySet {
                array,
                index,
                field,
                value,
                array_type,
            },
            A::Alloc { out, elements } => I::ArrayAlloc {
                out,
                elements,
                array_type,
                safepoint: self.new_safepoint(ManagedCall),
                live: Live::default(),
            },
            A::AllocDynamic { out, count } => I::ArrayAllocDynamic {
                out,
                count,
                array_type,
                safepoint: self.new_safepoint(ManagedCall),
                overflow_message: self.trap_message("array size overflow"),
                live: Live::default(),
            },
            A::Assembly { out, parts } => I::ArrayAssembly {
                out,
                parts,
                array_type,
                safepoint: self.new_safepoint(ManagedCall),
                overflow_message: self.trap_message("array size overflow"),
                live: Live::default(),
            },
            A::Clone {
                out,
                operand,
                source_type,
            } => I::ArrayClone {
                out,
                operand,
                array_type,
                source_type,
                safepoint: self.new_safepoint(ManagedCall),
                live: Live::default(),
            },
        };
        self.push(op)
    }
}
