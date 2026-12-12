use scoop_ast as ast;
use scoop_hir as hir;

use crate::Lowerer;
use crate::globals::{PendingConst, PendingOrdinary};

use super::super::{ConstState, EvaluatedConst, NumericArguments};

impl Lowerer {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::globals::consts) fn evaluate_const_integer_method(
        &mut self,
        receiver: &ast::Expr,
        name: &ast::Ident,
        navigation: ast::Navigation,
        type_args: &[ast::CallTypeArgument],
        args: &[ast::CallArgument],
        expected: Option<hir::TypeId>,
        file: usize,
        declarations: &[PendingConst<'_>],
        ordinary: &[PendingOrdinary<'_>],
        states: &mut [ConstState],
        stack: &mut Vec<usize>,
        span: ast::Span,
    ) -> Option<EvaluatedConst> {
        if navigation != ast::Navigation::Direct || !type_args.is_empty() {
            self.error(
                scoop_source::DiagnosticCode::E1518,
                span,
                "const integer intrinsics require a direct non-generic call".to_string(),
            );
            return None;
        }
        let receiver_kind = match args {
            [] => self.select_const_integer_literal_receiver_kind(
                receiver,
                None,
                &name.text,
                expected,
                false,
                file,
                declarations,
                ordinary,
                states,
                stack,
            ),
            [argument] if matches!(argument.spread, ast::SpreadSyntax::Plain) => self
                .select_const_integer_literal_receiver_kind(
                    receiver,
                    Some(&argument.expression),
                    &name.text,
                    expected,
                    false,
                    file,
                    declarations,
                    ordinary,
                    states,
                    stack,
                ),
            _ => None,
        };
        let float_kind = self.select_const_float_method_kind(
            receiver,
            &name.text,
            args,
            expected,
            file,
            declarations,
            ordinary,
            states,
            stack,
        );
        let receiver_expected = receiver_kind
            .map(|kind| self.integer_type(kind))
            .or_else(|| float_kind.and_then(|kind| self.core_float_type(kind).ok()));
        let receiver = self.evaluate_const_expression(
            receiver,
            receiver_expected,
            file,
            declarations,
            ordinary,
            states,
            stack,
        )?;
        self.fold_numeric_call(
            receiver,
            name,
            NumericArguments::Method(args),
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
