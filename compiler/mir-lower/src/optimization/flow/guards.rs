//! Exact receiver facts implied by a successful test of an evaluated reference.

use super::{ActualType, Analysis, State, mir};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Guard {
    subject: mir::LocalId,
    actual: ActualType,
    pub positive: bool,
}

impl Guard {
    pub fn refine(self, state: &mut State) {
        let actual = self.actual;
        state.facts[self.subject.into_raw().into_u32() as usize].actual = actual;
        for facts in &mut state.facts {
            if facts.alias == Some(self.subject) {
                facts.actual = actual;
            }
        }
    }
}

impl Analysis<'_> {
    pub(super) fn guard(&self, expr: &mir::Expr, state: &State) -> Option<Guard> {
        // The copy-propagation pass uses reassignable representatives.
        // A saved predicate may only name a stable value in this body.
        if self.current_copies {
            return None;
        }
        let (mut operand, actual) = match &expr.kind {
            mir::ExprKind::IsInstance { operand, check_ty } => {
                let ActualType::Class(class) = self.static_type(check_ty) else {
                    return None;
                };
                (operand.as_ref(), ActualType::Class(class))
            }
            mir::ExprKind::ReceiverClass {
                operand,
                operation: mir::ReceiverClassOperation::Equals(class),
            } => (
                operand.as_ref(),
                match class {
                    mir::GuardedClass::Class(id) => ActualType::Class(*id),
                    mir::GuardedClass::Closure(id) => ActualType::Closure(*id),
                },
            ),
            mir::ExprKind::Unary {
                op: mir::UnOp::BoolNot,
                operand,
            } => {
                let mut guard = self.expression(operand, state).guard?;
                guard.positive = !guard.positive;
                return Some(guard);
            }
            _ => return None,
        };
        while let mir::ExprKind::Retype { operand: inner, .. } = &operand.kind {
            if !matches!(
                inner.ty,
                mir::Type::Any | mir::Type::Class(_) | mir::Type::Interface(_) | mir::Type::String
            ) {
                return None;
            }
            operand = inner;
        }
        let mir::ExprKind::Local(_) = operand.kind else {
            return None;
        };
        let subject = self.expression(operand, state).alias?;
        Some(Guard {
            subject,
            actual,
            positive: true,
        })
    }
}
