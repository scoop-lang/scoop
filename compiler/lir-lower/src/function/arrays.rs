use super::*;

pub(super) trait Arrays {
    type ArrayId;
    fn array_id(&self, id: mir::ClassId) -> Self::ArrayId;
    fn allocate_array(
        &mut self,
        class: mir::ClassId,
        out: lir::TempId,
        allocation: lir::ArrayAllocation<Self::ArrayId>,
    );
    fn array_access(
        &mut self,
        class: mir::ClassId,
        access: lir::ArrayAccess<lir::ArrayField>,
    ) -> StorageResult<()>;
}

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
        self.allocate_array(
            *array_type,
            out,
            lir::ArrayAllocation::Dynamic {
                count,
                overflow_message: (),
            },
        );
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
        self.allocate_array(*array_type, out, lir::ArrayAllocation::Literal { elements });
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
        self.allocate_array(
            *array_type,
            out,
            lir::ArrayAllocation::Assembly {
                parts,
                overflow_message: (),
            },
        );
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
        self.array_access(*array_type, lir::ArrayAccess::Get { out, array, index })?;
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
        self.array_access(*array_type, lir::ArrayAccess::Len { out, operand })?;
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
        self.allocate_array(
            *target_type,
            out,
            lir::ArrayAllocation::Clone {
                operand,
                source_type: self.array_id(*source_type),
            },
        );
        Ok(lir::Value::Temp(out))
    }
}

impl Arrays for FunctionLowerer<'_> {
    type ArrayId = lir::ArrayTypeId;
    fn array_id(&self, id: mir::ClassId) -> Self::ArrayId {
        self.array_type_id(id)
    }
    fn allocate_array(
        &mut self,
        class: mir::ClassId,
        out: lir::TempId,
        allocation: lir::ArrayAllocation<Self::ArrayId>,
    ) {
        use lir::ArrayAllocation as A;
        let allocation = match allocation {
            A::Dynamic { count, .. } => A::Dynamic {
                count,
                overflow_message: self.trap_message("array size overflow"),
            },
            A::Assembly { parts, .. } => A::Assembly {
                parts,
                overflow_message: self.trap_message("array size overflow"),
            },
            A::Literal { elements } => A::Literal { elements },
            A::Clone {
                operand,
                source_type,
            } => A::Clone {
                operand,
                source_type,
            },
        };
        let safepoint = self.new_safepoint(lir::SafepointSiteRole::ManagedCall);
        self.push(lir::Instruction::ArrayAllocate {
            out,
            array_type: self.array_type_id(class),
            allocation,
            safepoint,
            live: lir::StatepointLiveSet::default(),
        });
    }
    fn array_access(
        &mut self,
        class: mir::ClassId,
        access: lir::ArrayAccess<lir::ArrayField>,
    ) -> StorageResult<()> {
        self.push(lir::Instruction::ArrayAccess {
            array_type: self.array_type_id(class),
            access,
        });
        Ok(())
    }
}
