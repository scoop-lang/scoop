use super::*;
use lir::{IntegerKind as Kind, IntegerSignedness::Signed, IntegerWidth::*};

impl Writer<'_> {
    pub(super) fn convert(&mut self, conversion: Conversion) {
        match conversion {
            Conversion::Identity => {}
            Conversion::SignExtend8 => self.op(Op::I32Extend8S),
            Conversion::SignExtend16 => self.op(Op::I32Extend16S),
            Conversion::ZeroExtend8 => {
                self.op(Op::I32Const(255));
                self.op(Op::I32And);
            }
            Conversion::ZeroExtend16 => {
                self.op(Op::I32Const(65535));
                self.op(Op::I32And);
            }
        }
    }

    pub(super) fn integer(&mut self, v: Value, kind: Kind) -> Result<(), Error> {
        self.value(v)?;
        self.convert(Conversion::integer(kind));
        Ok(())
    }

    pub(super) fn scalar(&mut self, i: &I) -> Result<(), Error> {
        match *i {
            I::IntegerBinary {
                out,
                kind,
                operation,
                lhs,
                rhs,
            } => {
                use lir::IntegerBinaryOperation::*;
                self.value(lhs)?;
                self.value(rhs)?;
                self.op(match (operation, kind.width() == W64) {
                    (Add, false) => Op::I32Add,
                    (Add, true) => Op::I64Add,
                    (Subtract, false) => Op::I32Sub,
                    (Subtract, true) => Op::I64Sub,
                    (Multiply, false) => Op::I32Mul,
                    (Multiply, true) => Op::I64Mul,
                    (BitwiseAnd, false) => Op::I32And,
                    (BitwiseAnd, true) => Op::I64And,
                    (BitwiseOr, false) => Op::I32Or,
                    (BitwiseOr, true) => Op::I64Or,
                    (BitwiseXor, false) => Op::I32Xor,
                    (BitwiseXor, true) => Op::I64Xor,
                });
                self.convert(Conversion::integer(kind));
                self.save(out);
            }
            I::IntegerUnary {
                out,
                kind,
                operation,
                operand,
            } => {
                use lir::IntegerUnaryOperation::*;
                let wide = kind.width() == W64;
                match operation {
                    Plus => self.value(operand)?,
                    Negate => {
                        self.op(if wide {
                            Op::I64Const(0)
                        } else {
                            Op::I32Const(0)
                        });
                        self.value(operand)?;
                        self.op(if wide { Op::I64Sub } else { Op::I32Sub });
                    }
                    BitwiseNot => {
                        self.value(operand)?;
                        self.op(if wide {
                            Op::I64Const(-1)
                        } else {
                            Op::I32Const(-1)
                        });
                        self.op(if wide { Op::I64Xor } else { Op::I32Xor });
                    }
                }
                self.convert(Conversion::integer(kind));
                self.save(out);
            }
            I::IntegerConvert {
                out,
                source_kind,
                target_kind,
                operand,
            } => {
                self.integer(operand, source_kind)?;
                match (source_kind.width() == W64, target_kind.width() == W64) {
                    (true, false) => self.op(Op::I32WrapI64),
                    (false, true) if source_kind.signedness() == Signed => {
                        self.op(Op::I64ExtendI32S)
                    }
                    (false, true) => self.op(Op::I64ExtendI32U),
                    _ => {}
                }
                self.convert(Conversion::integer(target_kind));
                self.save(out);
            }
            I::SafeIntegerDivRem {
                out,
                kind,
                operation,
                lhs,
                rhs,
            } => {
                use lir::IntegerDivRemOperation::*;
                self.integer(lhs, kind)?;
                self.integer(rhs, kind)?;
                self.op(
                    match (operation, kind.width() == W64, kind.signedness() == Signed) {
                        (Divide, false, false) => Op::I32DivU,
                        (Divide, false, true) => Op::I32DivS,
                        (Divide, true, false) => Op::I64DivU,
                        (Divide, true, true) => Op::I64DivS,
                        (Remainder, false, false) => Op::I32RemU,
                        (Remainder, false, true) => Op::I32RemS,
                        (Remainder, true, false) => Op::I64RemU,
                        (Remainder, true, true) => Op::I64RemS,
                    },
                );
                self.convert(Conversion::integer(kind));
                self.save(out);
            }
            I::IntegerShift {
                out,
                kind,
                operation,
                value,
                normalized_count,
            } => {
                use lir::IntegerShiftOperation::*;
                self.value(value)?;
                let mut extend = Conversion::integer(kind);
                if operation != Left {
                    extend = Conversion::integer(Kind::new(
                        if operation == ArithmeticRight {
                            Signed
                        } else {
                            lir::IntegerSignedness::Unsigned
                        },
                        kind.width(),
                    ));
                }
                self.convert(extend);
                self.value(normalized_count)?;
                self.op(match (operation, kind.width() == W64) {
                    (Left, false) => Op::I32Shl,
                    (Left, true) => Op::I64Shl,
                    (ArithmeticRight, false) => Op::I32ShrS,
                    (ArithmeticRight, true) => Op::I64ShrS,
                    (LogicalRight, false) => Op::I32ShrU,
                    (LogicalRight, true) => Op::I64ShrU,
                });
                self.convert(Conversion::integer(kind));
                self.save(out);
            }
            I::IntegerCompare {
                out,
                kind,
                comparison,
                lhs,
                rhs,
            } => {
                self.compare(kind, comparison, lhs, rhs)?;
                self.save(out);
            }
            I::IntegerCompareTo {
                out,
                operand_kind,
                lhs,
                rhs,
            } => {
                self.compare(operand_kind, lir::IntegerComparison::Greater, lhs, rhs)?;
                self.compare(operand_kind, lir::IntegerComparison::Less, lhs, rhs)?;
                self.op(Op::I32Sub);
                self.op(Op::I64ExtendI32S);
                self.save(out);
            }
            I::BinOp { out, op, lhs, rhs } => {
                self.value(lhs)?;
                self.value(rhs)?;
                if self.is_ref(lhs) {
                    self.op(Op::RefEq);
                    if op == lir::BinOp::Ne {
                        self.op(Op::I32Eqz);
                    }
                } else {
                    self.op(match op {
                        lir::BinOp::Eq => Op::I32Eq,
                        lir::BinOp::Ne => Op::I32Ne,
                        lir::BinOp::MachineEq(_) => Op::I64Eq,
                    });
                }
                self.save(out);
            }
            I::UnaryOp {
                out,
                op: lir::UnOp::Not,
                operand,
            } => {
                self.value(operand)?;
                self.op(Op::I32Eqz);
                self.save(out);
            }
            _ => {
                return Err(Error::InvalidBody(format!(
                    "invalid Wasm instruction {i:?}"
                )));
            }
        }
        Ok(())
    }

    fn compare(
        &mut self,
        kind: Kind,
        comparison: lir::IntegerComparison,
        lhs: Value,
        rhs: Value,
    ) -> Result<(), Error> {
        use lir::IntegerComparison::*;
        self.integer(lhs, kind)?;
        self.integer(rhs, kind)?;
        self.op(
            match (comparison, kind.width() == W64, kind.signedness() == Signed) {
                (Equal, false, _) => Op::I32Eq,
                (Equal, true, _) => Op::I64Eq,
                (NotEqual, false, _) => Op::I32Ne,
                (NotEqual, true, _) => Op::I64Ne,
                (Less, false, false) => Op::I32LtU,
                (Less, false, true) => Op::I32LtS,
                (Less, true, false) => Op::I64LtU,
                (Less, true, true) => Op::I64LtS,
                (LessOrEqual, false, false) => Op::I32LeU,
                (LessOrEqual, false, true) => Op::I32LeS,
                (LessOrEqual, true, false) => Op::I64LeU,
                (LessOrEqual, true, true) => Op::I64LeS,
                (Greater, false, false) => Op::I32GtU,
                (Greater, false, true) => Op::I32GtS,
                (Greater, true, false) => Op::I64GtU,
                (Greater, true, true) => Op::I64GtS,
                (GreaterOrEqual, false, false) => Op::I32GeU,
                (GreaterOrEqual, false, true) => Op::I32GeS,
                (GreaterOrEqual, true, false) => Op::I64GeU,
                (GreaterOrEqual, true, true) => Op::I64GeS,
            },
        );
        Ok(())
    }
}
