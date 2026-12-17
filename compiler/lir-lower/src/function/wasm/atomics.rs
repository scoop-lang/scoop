//! A single-threaded instance cannot be reentered between the read and
//! conditional write. Keep both interface components and compare only identity.
use super::*;
use lir::{AtomicRmwOperation as R, Instruction as I, IntegerBinaryOperation as B, Value};

impl<'a> FunctionLowerer<'a, Wasm<'a>> {
    pub(super) fn atomic(
        &mut self,
        expr: &mir::AtomicExpression<mir::Expr>,
    ) -> StorageResult<Value> {
        use mir::AtomicOperation as A;
        let mir::Type::Class(id) = expr.object.ty else {
            return Err(Invalid("expected atomic object"));
        };
        let mir::ClassRepresentation::Intrinsic(mir::IntrinsicClassRepresentation::Atomic(storage)) =
            &self.module.classes[id].representation
        else {
            return Err(Invalid("expected atomic class"));
        };
        let payload = atomic_payload(storage);
        let field = Field {
            owner: self.target.projection.heap_id(self.module, &expr.object.ty),
            index: 0,
        };
        let atomic = self.atomic_operands(expr, |_, value, _| value)?;
        let object = atomic.object;
        if let A::Store { value, .. } = atomic.operation {
            self.emit(Operation::StructSet {
                object,
                field,
                value,
            });
            return Ok(self.unit_value());
        }
        let ty = self.value_type(&payload);
        let out = self.new_temp(ty.clone());
        self.emit(Operation::StructGet { out, object, field });
        let observed = Value::Temp(out);
        match atomic.operation {
            A::Load { .. } => Ok(observed),
            A::Store { .. } => unreachable!("store has no read"),
            A::Rmw {
                operation, value, ..
            } => {
                let value = if operation == R::Exchange {
                    value
                } else {
                    let kind = integer_kind(if atomic.kind == lir::AtomicValueKind::Long {
                        mir::IntegerKind::SIGNED_64
                    } else {
                        mir::IntegerKind::SIGNED_32
                    });
                    let result = self.new_temp(ty);
                    let operation = match operation {
                        R::Add => B::Add,
                        R::Subtract => B::Subtract,
                        R::And => B::BitwiseAnd,
                        R::Or => B::BitwiseOr,
                        R::Xor => B::BitwiseXor,
                        R::Exchange => unreachable!("exchange is a direct store"),
                    };
                    self.push(I::IntegerBinary {
                        out: result,
                        kind,
                        operation,
                        lhs: observed,
                        rhs: value,
                    });
                    Value::Temp(result)
                };
                self.emit(Operation::StructSet {
                    object,
                    field,
                    value,
                });
                Ok(observed)
            }
            A::CompareExchange {
                expected,
                value,
                result,
                ..
            } => {
                let success = self.new_temp(lir::LirType::I1);
                match payload {
                    mir::Type::Integer(kind) => self.push(I::IntegerCompare {
                        out: success,
                        kind: integer_kind(kind),
                        comparison: lir::IntegerComparison::Equal,
                        lhs: observed,
                        rhs: expected,
                    }),
                    _ => {
                        let (lhs, rhs) = if let lir::LirType::Aggregate(parts) = ty {
                            let first = parts.first().ok_or(Invalid("empty atomic reference"))?;
                            (
                                self.project(first.clone(), observed, 0),
                                self.project(first.clone(), expected, 0),
                            )
                        } else {
                            (observed, expected)
                        };
                        self.push(I::BinOp {
                            out: success,
                            op: lir::BinOp::Eq,
                            lhs,
                            rhs,
                        });
                    }
                }
                let cond = self.commit_exchange(success, object, field, value)?;
                Ok(match result {
                    lir::AtomicCompareExchangeResult::ObservedValue => observed,
                    lir::AtomicCompareExchangeResult::Success => cond,
                })
            }
        }
    }

    pub(super) fn compare_exchange_state(
        &mut self,
        kind: mir::MachineScalarKind,
        object: &mir::Expr,
        index: u32,
        expected: &mir::Expr,
        replacement: &mir::Expr,
    ) -> StorageResult<Value> {
        if !kind.is_atomic_state()
            || expected.ty != mir::Type::MachineScalar(kind)
            || replacement.ty != expected.ty
        {
            return Err(Invalid("coroutine state compare-exchange operands"));
        }
        let field = self.field(&object.ty, index)?;
        let object = self.lower_expr(object)?;
        let expected = self.lower_expr(expected)?;
        let value = self.lower_expr(replacement)?;
        let kind = machine_scalar_kind(kind);
        let out = self.new_temp(lir::LirType::MachineScalar(kind));
        self.emit(Operation::StructGet { out, object, field });
        let observed = Value::Temp(out);
        let success = self.new_temp(lir::LirType::I1);
        self.push(I::BinOp {
            out: success,
            op: lir::BinOp::MachineEq(kind),
            lhs: observed,
            rhs: expected,
        });
        self.commit_exchange(success, object, field, value)?;
        Ok(observed)
    }

    fn commit_exchange(
        &mut self,
        success: lir::TempId,
        object: Value,
        field: Field,
        value: Value,
    ) -> StorageResult<Value> {
        self.finish_protected_block()?;
        let write = self.new_block("atomic.replace");
        let done = self.new_block("atomic.done");
        let cond = Value::Temp(success);
        self.seal(lir::Terminator::CondBr {
            cond,
            then_block: write,
            else_block: done,
            loop_unroll: None,
            weights: None,
        });
        self.current = write;
        self.current_sealed = false;
        self.emit(Operation::StructSet {
            object,
            field,
            value,
        });
        self.seal(lir::Terminator::Br(done));
        self.current = done;
        self.current_sealed = false;

        Ok(cond)
    }
}
