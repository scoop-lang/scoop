//! IEEE operations shared by Float and Double. Wasm predicates alone do
//! not give Scoop's ordering of NaNs.
use super::*;
use enc::BlockType::Empty;
use lir::{
    FloatBinaryOperator as Binary, FloatKind as Kind, FloatUnaryOperator as Unary,
    IntegerSignedness::Signed, IntegerWidth::*,
};

fn number(kind: Kind, x: f64) -> Op<'static> {
    match kind {
        Kind::F32 => Op::F32Const((x as f32).into()),
        Kind::F64 => Op::F64Const(x.into()),
    }
}

impl Writer<'_> {
    pub(super) fn float_conversion(
        &mut self,
        conv: lir::LirFloatConversion,
        v: Value,
    ) -> Result<(), Error> {
        use scoop_identity::FloatConversion::*;
        match conv {
            FromInteger { source, target } => {
                self.integer(v, source)?;
                self.op(
                    match (target, source.width() == W64, source.signedness() == Signed) {
                        (Kind::F32, false, true) => Op::F32ConvertI32S,
                        (Kind::F32, false, false) => Op::F32ConvertI32U,
                        (Kind::F32, true, true) => Op::F32ConvertI64S,
                        (Kind::F32, true, false) => Op::F32ConvertI64U,
                        (Kind::F64, false, true) => Op::F64ConvertI32S,
                        (Kind::F64, false, false) => Op::F64ConvertI32U,
                        (Kind::F64, true, true) => Op::F64ConvertI64S,
                        (Kind::F64, true, false) => Op::F64ConvertI64U,
                    },
                );
            }
            BetweenFloats { source, target } => {
                self.value(v)?;
                match (source, target) {
                    (Kind::F32, Kind::F64) => self.op(Op::F64PromoteF32),
                    (Kind::F64, Kind::F32) => self.op(Op::F32DemoteF64),
                    _ => {}
                }
            }
            ToInteger { source, target } => {
                self.value(v)?;
                let signed = target.signedness() == Signed;
                // Saturate before narrowing. IEEE min/max propagate NaN,
                // which trunc_sat then maps to zero.
                if matches!(target.width(), W8 | W16) {
                    let bits = if target.width() == W8 { 8 } else { 16 };
                    let bound = 1_i32 << (bits - i32::from(signed));
                    self.op(number(source, f64::from(bound - 1)));
                    self.op(if source == Kind::F32 {
                        Op::F32Min
                    } else {
                        Op::F64Min
                    });
                    if signed {
                        self.op(number(source, -f64::from(bound)));
                        self.op(if source == Kind::F32 {
                            Op::F32Max
                        } else {
                            Op::F64Max
                        });
                    }
                }
                self.op(match (source, target.width() == W64, signed) {
                    (Kind::F32, false, true) => Op::I32TruncSatF32S,
                    (Kind::F32, false, false) => Op::I32TruncSatF32U,
                    (Kind::F32, true, true) => Op::I64TruncSatF32S,
                    (Kind::F32, true, false) => Op::I64TruncSatF32U,
                    (Kind::F64, false, true) => Op::I32TruncSatF64S,
                    (Kind::F64, false, false) => Op::I32TruncSatF64U,
                    (Kind::F64, true, true) => Op::I64TruncSatF64S,
                    (Kind::F64, true, false) => Op::I64TruncSatF64U,
                });
            }
        }
        Ok(())
    }

    pub(super) fn float_unary(&mut self, k: Kind, op: Unary, v: Value) -> Result<(), Error> {
        use Unary::*;
        let single = k == Kind::F32;
        self.value(v)?;
        match op {
            Plus => {}
            Negate => self.op(if single { Op::F32Neg } else { Op::F64Neg }),
            Increment | Decrement => {
                self.op(number(k, if op == Increment { 1.0 } else { -1.0 }));
                self.op(if single { Op::F32Add } else { Op::F64Add });
            }
            IsNaN => {
                self.value(v)?;
                self.op(if single { Op::F32Ne } else { Op::F64Ne });
            }
            IsInfinite | IsFinite => {
                self.op(if single { Op::F32Abs } else { Op::F64Abs });
                self.op(number(k, f64::INFINITY));
                self.op(match (single, op == IsInfinite) {
                    (true, true) => Op::F32Eq,
                    (true, false) => Op::F32Lt,
                    (false, true) => Op::F64Eq,
                    (false, false) => Op::F64Lt,
                });
            }
        }
        Ok(())
    }

    // a > b iff the IEEE relation holds, or only a is NaN.
    fn greater(&mut self, k: Kind, a: Value, b: Value) -> Result<(), Error> {
        self.value(a)?;
        self.value(b)?;
        self.op(if k == Kind::F32 { Op::F32Gt } else { Op::F64Gt });
        self.float_unary(k, Unary::IsNaN, a)?;
        self.float_unary(k, Unary::IsNaN, b)?;
        self.op(Op::I32Eqz);
        self.op(Op::I32And);
        self.op(Op::I32Or);
        Ok(())
    }

    pub(super) fn float_binary(
        &mut self,
        k: Kind,
        op: Binary,
        a: Value,
        b: Value,
    ) -> Result<(), Error> {
        use Binary::*;
        let single = k == Kind::F32;
        match op {
            CompareTo => {
                self.greater(k, a, b)?;
                self.greater(k, b, a)?;
                self.op(Op::I32Sub);
                self.op(Op::I64ExtendI32S);
            }
            Equal | NotEqual => {
                self.value(a)?;
                self.value(b)?;
                self.op(if single { Op::F32Eq } else { Op::F64Eq });
                self.float_unary(k, Unary::IsNaN, a)?;
                self.float_unary(k, Unary::IsNaN, b)?;
                self.op(Op::I32And);
                self.op(Op::I32Or);
                if op == NotEqual {
                    self.op(Op::I32Eqz);
                }
            }
            Greater | Less | GreaterEqual | LessEqual => {
                if matches!(op, Greater | LessEqual) {
                    self.greater(k, a, b)?;
                } else {
                    self.greater(k, b, a)?;
                }
                if matches!(op, LessEqual | GreaterEqual) {
                    self.op(Op::I32Eqz);
                }
            }
            Remainder => self.remainder(k, a, b)?,
            Add | Subtract | Multiply | Divide => {
                self.value(a)?;
                self.value(b)?;
                self.op(match (op, single) {
                    (Add, true) => Op::F32Add,
                    (Add, false) => Op::F64Add,
                    (Subtract, true) => Op::F32Sub,
                    (Subtract, false) => Op::F64Sub,
                    (Multiply, true) => Op::F32Mul,
                    (Multiply, false) => Op::F64Mul,
                    (Divide, true) => Op::F32Div,
                    (Divide, false) => Op::F64Div,
                    _ => unreachable!(),
                });
            }
        }
        Ok(())
    }

    // Binary long division. Doubling the divisor is exact even for
    // subnormals, and subtraction occurs only when x/2 < y <= x.
    // Forming x/y first would round a large quotient or overflow.
    fn remainder(&mut self, k: Kind, a: Value, b: Value) -> Result<(), Error> {
        let single = k == Kind::F32;
        let ty = if single {
            MemberType::F32
        } else {
            MemberType::F64
        };
        let x = index(self.types.len())?;
        self.types.push(ty);
        let y = index(self.types.len())?;
        self.types.push(ty);
        self.value(a)?;
        self.op(if single { Op::F32Abs } else { Op::F64Abs });
        self.op(Op::LocalTee(x));
        self.op(number(k, f64::INFINITY));
        self.op(if single { Op::F32Lt } else { Op::F64Lt });
        self.value(b)?;
        self.op(if single { Op::F32Abs } else { Op::F64Abs });
        self.op(Op::LocalTee(y));
        self.op(number(k, 0.0));
        self.op(if single { Op::F32Gt } else { Op::F64Gt });
        self.op(Op::I32And);
        self.op(Op::If(enc::BlockType::Result(if single {
            enc::ValType::F32
        } else {
            enc::ValType::F64
        })));
        self.op(Op::Block(Empty));
        self.op(Op::Loop(Empty));
        self.op(Op::LocalGet(y));
        self.op(Op::LocalGet(y));
        self.op(if single { Op::F32Add } else { Op::F64Add });
        self.op(Op::LocalGet(x));
        self.op(if single { Op::F32Gt } else { Op::F64Gt });
        self.op(Op::BrIf(1));
        self.op(Op::LocalGet(y));
        self.op(Op::LocalGet(y));
        self.op(if single { Op::F32Add } else { Op::F64Add });
        self.op(Op::LocalSet(y));
        self.op(Op::Br(0));
        self.op(Op::End);
        self.op(Op::End);
        self.op(Op::Block(Empty));
        self.op(Op::Loop(Empty));
        self.op(Op::LocalGet(x));
        self.op(Op::LocalGet(y));
        self.op(if single { Op::F32Ge } else { Op::F64Ge });
        self.op(Op::If(Empty));
        self.op(Op::LocalGet(x));
        self.op(Op::LocalGet(y));
        self.op(if single { Op::F32Sub } else { Op::F64Sub });
        self.op(Op::LocalSet(x));
        self.op(Op::End);
        self.op(Op::LocalGet(y));
        self.value(b)?;
        self.op(if single { Op::F32Abs } else { Op::F64Abs });
        self.op(if single { Op::F32Eq } else { Op::F64Eq });
        self.op(Op::BrIf(1));
        self.op(Op::LocalGet(y));
        self.op(number(k, 0.5));
        self.op(if single { Op::F32Mul } else { Op::F64Mul });
        self.op(Op::LocalSet(y));
        self.op(Op::Br(0));
        self.op(Op::End);
        self.op(Op::End);
        self.op(Op::LocalGet(x));
        self.value(a)?;
        self.op(if single {
            Op::F32Copysign
        } else {
            Op::F64Copysign
        });
        self.op(Op::Else);
        self.op(number(k, f64::NAN));
        self.op(Op::End);
        Ok(())
    }
}
