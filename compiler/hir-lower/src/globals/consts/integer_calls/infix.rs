use scoop_ast as ast;
use scoop_hir as hir;

use crate::Lowerer;
use crate::globals::{PendingConst, PendingOrdinary};

use super::super::{ConstState, EvaluatedConst, NumericArguments};

impl Lowerer {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::globals::consts) fn evaluate_const_integer_infix(
        &mut self,
        lhs: &ast::Expr,
        target: &ast::InfixTarget,
        rhs: &ast::Expr,
        expected: Option<hir::TypeId>,
        file: usize,
        declarations: &[PendingConst<'_>],
        ordinary: &[PendingOrdinary<'_>],
        states: &mut [ConstState],
        stack: &mut Vec<usize>,
        span: ast::Span,
    ) -> Option<EvaluatedConst> {
        let ast::InfixTarget::Named(name) = target else {
            self.error(
                scoop_source::DiagnosticCode::E1518,
                span,
                "const initializer cannot invoke an untyped infix callable".to_string(),
            );
            return None;
        };
        let receiver_expected = self
            .select_const_integer_literal_receiver_kind(
                lhs,
                Some(rhs),
                &name.text,
                expected,
                true,
                file,
                declarations,
                ordinary,
                states,
                stack,
            )
            .map(|kind| self.integer_type(kind));
        let left = self.evaluate_const_expression(
            lhs,
            receiver_expected,
            file,
            declarations,
            ordinary,
            states,
            stack,
        )?;
        self.fold_numeric_call(
            left,
            name,
            NumericArguments::Infix(rhs),
            span,
            |lowerer, expr, ty| {
                lowerer.evaluate_const_expression(
                    expr,
                    Some(ty),
                    file,
                    declarations,
                    ordinary,
                    states,
                    stack,
                )
            },
        )
    }
}
