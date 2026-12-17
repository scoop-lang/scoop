use super::*;

pub(super) enum BorrowAction {
    Begin(lir::TempId),
    End(lir::Value),
    Pointer(lir::TempId),
    Length(lir::TempId),
}

impl<'a, T> FunctionLowerer<'a, T>
where
    Self: Operations<'a>,
{
    pub(super) fn lower_data_borrow_operation(
        &mut self,
        op: &mir::DataBorrowOperation<mir::Expr>,
    ) -> StorageResult<lir::Value> {
        use mir::DataBorrowOperationKind as K;
        let object = self.lower_expr(&op.object)?;
        let action = match &op.kind {
            K::Begin => BorrowAction::Begin(self.new_temp(lir::RAW_PTR)),
            K::End { state } => BorrowAction::End(self.lower_expr(state)?),
            K::Length => BorrowAction::Length(self.new_temp(lir::LirType::I64)),
            K::DataPointer => BorrowAction::Pointer(self.new_temp(lir::RAW_PTR)),
        };
        let result = match action {
            BorrowAction::Begin(out) | BorrowAction::Pointer(out) | BorrowAction::Length(out) => {
                lir::Value::Temp(out)
            }
            BorrowAction::End(_) => self.unit_value(),
        };
        self.borrow(op.source, object, action);
        Ok(result)
    }
}
