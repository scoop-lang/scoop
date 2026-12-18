use super::{Loop, mir};

pub(super) fn literal(kind: mir::IntegerKind, bits: u64) -> mir::Expr {
    mir::Expr::integer(
        mir::MirIntegerConstant::from_raw_bits(kind, bits)
            .expect("count or stride fits the induction width"),
    )
}

impl Loop {
    pub(super) fn counter_kind(&self) -> mir::IntegerKind {
        if self.step == 1 && self.nonnegative {
            self.kind
        } else {
            mir::IntegerKind::new(mir::IntegerSignedness::Unsigned, self.kind.width())
        }
    }

    /// The original signed header predicate is true here. The unsigned
    /// difference is exact even across zero. Only the last update of this
    /// run can wrap; the original header will test its actual value again.
    pub(super) fn trip_count(&self) -> mir::Expr {
        use mir::IntegerBinaryOperator as Op;
        let kind = self.counter_kind();
        let binary = |op, lhs, rhs| {
            mir::Expr::integer_binary(mir::IntegerBinaryOperation::new(kind, op), lhs, rhs)
        };
        let index = mir::Expr::local(self.index, mir::Type::Integer(self.kind));
        let (high, low) = if self.step > 0 {
            (self.bound.clone(), index)
        } else {
            (index, self.bound.clone())
        };
        let difference = mir::Expr::integer_binary(
            mir::IntegerBinaryOperation::new(self.kind, Op::Subtract),
            high,
            low,
        );
        let distance = if self.kind == kind {
            difference
        } else {
            mir::Expr::integer_conversion(mir::IntegerConversion::new(self.kind, kind), difference)
        };
        let magnitude = self.step.unsigned_abs() as u64;
        if magnitude == 1 {
            return distance;
        }
        // ceil(distance / magnitude), without overflowing at either width.
        let preceding = binary(Op::Subtract, distance, literal(kind, 1));
        let full_steps = mir::Expr::safe_integer_div_rem(
            mir::SafeIntegerDivRemOperation::new(kind, mir::SafeIntegerDivRemOperator::Divide),
            preceding,
            literal(kind, magnitude),
        );
        binary(Op::Add, full_steps, literal(kind, 1))
    }
}
