use super::*;
use lir::{LirType as T, Value};

impl<'a> FunctionLowerer<'a, Wasm<'a>> {
    pub(super) fn static_address(&mut self, global: mir::GlobalId) -> StorageResult<Value> {
        if !self.target.projection.linear_globals.contains(&global) {
            return Err(Invalid("address of managed static"));
        }
        let id = self.target.projection.globals[&global];
        let out = self.new_temp(lir::RAW_PTR);
        self.emit(Operation::StaticAddress { out, id });
        Ok(Value::Temp(out))
    }
    pub(super) fn initialization(
        &mut self,
        op: mir::RuntimeFn,
        call: &mir::Call,
        ty: &mir::Type,
    ) -> StorageResult<Value> {
        use mir::RuntimeFn as R;
        let Some(mir::Expr {
            kind: mir::ExprKind::InitializationUnitAddress(unit),
            ..
        }) = call.args.first()
        else {
            return Err(Invalid("missing initialization unit"));
        };
        let root = self.module.initialization_units[*unit].failure_root;
        let global = self.module.initialization_failure_roots[root].global;
        let id = self.target.projection.globals[&global];
        if matches!(op, R::InitializationSucceed | R::InitializationFail) {
            let failed = op == R::InitializationFail;
            if failed {
                let value = self.lower_expr(&call.args[1])?;
                self.emit(Operation::StaticSet { value, id });
            }
            self.emit(Operation::Finish { id, failed });
            return Ok(self.unit_value());
        }
        let ty = self.value_type(ty);
        let out = self.new_temp(ty.clone());
        match op {
            R::InitializationEnter => self.emit(Operation::Enter { id, out }),
            R::InitializationFailure => self.emit(Operation::StaticGet { id, out }),
            R::InitializationCycleMessage => {
                let path = self.new_temp(T::Aggregate(vec![lir::RAW_PTR, T::I64]));
                self.emit(Operation::Cycle { out: path, id });
                let pointer = self.project(lir::RAW_PTR, Value::Temp(path), 0);
                let length = self.project(T::I64, Value::Temp(path), 1);
                let text = self.new_temp(ty);
                self.emit_string_copy(
                    text,
                    lir::StringCopySource::Utf8 { pointer, length },
                    &mir::Type::String,
                );
                self.emit_string_concat(
                    out,
                    vec![
                        lir::StringConcatPart::Literal("initialization cycle: ".into()),
                        lir::StringConcatPart::Value(Value::Temp(text)),
                    ],
                );
            }
            _ => unreachable!("non-initialization operation"),
        }
        Ok(Value::Temp(out))
    }
}
