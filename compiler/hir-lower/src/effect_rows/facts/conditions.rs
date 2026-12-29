use super::*;
use hir::{BinOp, IntegerBinaryOperator as IntOp, IntegerExpression};

#[derive(Clone, Copy)]
pub(super) enum Term {
    Local(Local),
    Length(Local),
    Zero,
}

impl Facts {
    pub(super) fn term(&self, expr: &Expr) -> Option<Term> {
        if zero(expr) {
            return Some(Term::Zero);
        }
        if let E::ArrayLen(array) = &expr.kind {
            return Some(Term::Length(self.source(local(array)?)));
        }
        let id = self.source(local(expr)?);
        if self.known.contains(&Fact::Zero(id)) {
            return Some(Term::Zero);
        }
        for fact in &self.known {
            if let Fact::Length(size, array) = *fact
                && size == id
            {
                return Some(Term::Length(array));
            }
        }
        Some(Term::Local(id))
    }

    fn less(&mut self, lhs: &Expr, rhs: &Expr, strict: bool) {
        use Term::*;
        match (self.term(lhs), self.term(rhs)) {
            (Some(Zero), Some(Local(id))) => {
                self.add(Fact::Nonnegative(id));
                if strict {
                    self.add(Fact::Nonzero(id));
                }
            }
            (Some(Local(id)), Some(Zero)) if strict => self.add(Fact::Nonzero(id)),
            (Some(Zero), Some(Length(id))) if strict => self.add(Fact::Nonempty(id)),
            (Some(Local(index)), Some(Length(array))) if strict => {
                self.add(Fact::BelowLength(index, array))
            }
            _ => {}
        }
    }

    fn equality(&mut self, lhs: &Expr, rhs: &Expr, equal: bool) {
        use Term::*;
        let terms = (self.term(lhs), self.term(rhs));
        match terms {
            (Some(Zero), Some(Local(id))) | (Some(Local(id)), Some(Zero)) if equal => {
                self.add(Fact::Zero(id));
                self.add(Fact::Nonnegative(id));
            }
            (Some(Zero), Some(Local(id))) | (Some(Local(id)), Some(Zero)) => {
                self.add(Fact::Nonzero(id))
            }
            (Some(Zero), Some(Length(id))) | (Some(Length(id)), Some(Zero)) if !equal => {
                self.add(Fact::Nonempty(id))
            }
            _ => {}
        }
    }
}

// An effectful right operand might have changed a mutable value mentioned by
// the left predicate before the composite Boolean is consulted again.
fn stable_expression(value: &Expr) -> bool {
    match &value.kind {
        E::Local(_) | E::IntegerLiteral(_) | E::BoolLiteral(_) => true,
        E::ArrayLen(x)
        | E::IsSome(x)
        | E::Unary { operand: x, .. }
        | E::PrimitiveUnary { operand: x, .. }
        | E::IsInstance { operand: x, .. }
        | E::VariantTest { operand: x, .. } => stable_expression(x),
        E::IntegerOperation(op) => op.operands().all(|x| stable_expression(x)),
        E::Binary { lhs, rhs, .. } => stable_expression(lhs) && stable_expression(rhs),
        _ => false,
    }
}

// Derived enum equality first compares tags. Against None it cannot
// consult an element equality implementation, even for Option<Option<T>>.
pub(super) fn compared_to_none(state: &Lowerer, expr: &Expr) -> Option<Local> {
    let E::MethodCall {
        callee:
            hir::MethodCallee::DerivedEquality(_) | hir::MethodCallee::ImportedDerivedEquality { .. },
        receiver,
        args,
    } = &expr.kind
    else {
        return None;
    };
    let [argument] = args.as_slice() else {
        return None;
    };
    if argument.ty != receiver.ty || state.as_option(receiver.ty).is_none() {
        return None;
    }
    let none = |expr: &Expr| match &expr.kind {
        E::NoneLiteral => true,
        E::VariantConstruct { variant, .. } => option_variant(state, variant.variant, false),
        _ => false,
    };
    if none(argument) {
        local(receiver)
    } else if none(receiver) {
        local(argument)
    } else {
        None
    }
}

impl Analysis<'_> {
    pub(super) fn refine(
        &self,
        state: &Lowerer,
        mut facts: Facts,
        value: &Expr,
        outcome: bool,
    ) -> Option<Facts> {
        match &value.kind {
            E::BoolLiteral(v) if *v != outcome => return None,
            E::Local(id) => {
                if let Some(guards) = facts.guards.get(id) {
                    facts.known.extend(guards[usize::from(outcome)].clone()?);
                }
            }
            E::MethodCall { .. } => {
                if let Some((Getter::Presence(present), receiver)) = core_getter(state, value)
                    && present == outcome
                    && let Some(id) = local(receiver)
                {
                    facts.add(Fact::Present(facts.source(id)));
                } else if !outcome && let Some(id) = compared_to_none(state, value) {
                    facts.add(Fact::Present(facts.source(id)));
                }
            }
            E::IsSome(x) if outcome => {
                if let Some(id) = local(x) {
                    facts.add(Fact::Present(facts.source(id)));
                }
            }
            E::VariantTest { operand, variant } if state.as_option(operand.ty).is_some() => {
                if let Some(id) = local(operand)
                    && option_variant(state, variant.variant, outcome)
                {
                    facts.add(Fact::Present(facts.source(id)));
                }
            }
            E::IsInstance { operand, check_ty } if outcome => {
                if let Some(id) = local(operand) {
                    facts.add(Fact::Checked(facts.source(id), *check_ty));
                }
            }
            E::Unary {
                op: hir::UnOp::Not,
                operand,
            }
            | E::PrimitiveUnary {
                kind: hir::PrimitiveUnaryKind::BooleanNot,
                operand,
            } => return self.refine(state, facts, operand, !outcome),
            E::Binary {
                op: op @ (BinOp::And | BinOp::Or),
                lhs,
                rhs,
            } => {
                let enter = *op == BinOp::And;
                let both = self
                    .refine(state, facts.clone(), lhs, enter)
                    .and_then(|mut left| {
                        if !stable_expression(rhs) {
                            self.invalidate_mutable(&mut left);
                        }
                        self.refine(state, left, rhs, outcome)
                    });
                if enter == outcome {
                    return both;
                }
                let bypass = self.refine(state, facts, lhs, !enter);
                return match (both, bypass) {
                    (Some(left), Some(right)) => Some(left.merge(right)),
                    (left, right) => left.or(right),
                };
            }
            E::IntegerOperation(IntegerExpression::Binary {
                operation: IntOp::Equals,
                lhs,
                rhs,
                ..
            }) => facts.equality(lhs, rhs, outcome),
            E::Binary { op, lhs, rhs } if zero(rhs) => {
                // Relational syntax lowers through the selected compareTo.
                // Only an actual integer intrinsic has numeric ordering.
                if let E::IntegerOperation(IntegerExpression::Binary {
                    operation: IntOp::CompareTo,
                    lhs: a,
                    rhs: b,
                    ..
                }) = &lhs.kind
                {
                    match (op, outcome) {
                        (BinOp::Lt, true) | (BinOp::Ge, false) => facts.less(a, b, true),
                        (BinOp::Le, true) | (BinOp::Gt, false) => facts.less(a, b, false),
                        (BinOp::Gt, true) | (BinOp::Le, false) => facts.less(b, a, true),
                        (BinOp::Ge, true) | (BinOp::Lt, false) => facts.less(b, a, false),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        Some(facts)
    }
}
