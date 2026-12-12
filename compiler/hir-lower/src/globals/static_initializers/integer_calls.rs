use super::*;

impl Lowerer {
    pub(super) fn probe_static_integer_kind(
        &self,
        expression: &ast::Expr,
        expected: Option<hir::IntegerKind>,
    ) -> Option<hir::IntegerKind> {
        let mut probe = self.clone();
        let expected = expected.map(|kind| probe.integer_type(kind));
        let evaluated = probe.evaluate_static_value(expression, expected)?;
        let hir::ConstPropertyValue::Integer(value) = evaluated.value else {
            return None;
        };
        matches!(probe.types[evaluated.ty], hir::Type::Integer(kind) if kind == value.kind())
            .then_some(value.kind())
    }

    pub(super) fn select_static_integer_literal_receiver_kind(
        &self,
        receiver: &ast::Expr,
        argument: Option<&ast::Expr>,
        source_name: &str,
        expected: Option<hir::TypeId>,
        require_infix: bool,
    ) -> Option<hir::IntegerKind> {
        let candidates = crate::expr::integer_literal_candidate_kinds(receiver)?;
        let mut applicable = candidates
            .into_iter()
            .filter(|&kind| {
                let Some(resolved) = self.resolve_const_integer_intrinsic(kind, source_name) else {
                    return false;
                };
                if require_infix && !resolved.is_infix {
                    return false;
                }
                match (
                    self.const_integer_intrinsic_argument_kind(kind, source_name),
                    argument,
                ) {
                    (Some(argument_kind), Some(argument)) => {
                        self.probe_static_integer_kind(argument, Some(argument_kind))
                            == Some(argument_kind)
                    }
                    (None, None) => true,
                    (Some(_), None) | (None, Some(_)) => false,
                }
            })
            .collect::<Vec<_>>();
        let expected_kind = expected.and_then(|expected| match self.types[expected] {
            hir::Type::Integer(kind)
                if self.const_integer_receiver_expected(source_name, Some(expected))
                    == Some(expected) =>
            {
                Some(kind)
            }
            _ => None,
        });
        let preferred = expected_kind
            .or_else(|| crate::expr::integer_literal_default_kind(receiver))
            .and_then(|kind| applicable.iter().position(|candidate| *candidate == kind))
            .or_else(|| (applicable.len() == 1).then_some(0))?;
        Some(applicable.swap_remove(preferred))
    }

    pub(super) fn select_static_equality_integer_kind(
        &self,
        left: &ast::Expr,
        right: &ast::Expr,
    ) -> Option<hir::IntegerKind> {
        if let Some(kind) = crate::expr::common_integer_literal_kind(&[left, right]) {
            return Some(kind);
        }
        if crate::expr::integer_literal_candidate_kinds(left).is_some() {
            let right_kind = self.probe_static_integer_kind(right, None)?;
            return crate::expr::integer_literal_accepts_kind(left, right_kind)
                .then_some(right_kind);
        }
        if crate::expr::integer_literal_candidate_kinds(right).is_some() {
            let left_kind = self.probe_static_integer_kind(left, None)?;
            return crate::expr::integer_literal_accepts_kind(right, left_kind)
                .then_some(left_kind);
        }
        None
    }

    pub(super) fn evaluate_static_integer_infix(
        &mut self,
        lhs: &ast::Expr,
        target: &ast::InfixTarget,
        rhs: &ast::Expr,
        expected: Option<hir::TypeId>,
        span: ast::Span,
    ) -> Option<StaticValue> {
        let ast::InfixTarget::Named(name) = target else {
            return None;
        };
        let receiver_expected = self
            .select_static_integer_literal_receiver_kind(lhs, Some(rhs), &name.text, expected, true)
            .map(|kind| self.integer_type(kind));
        let left = self.evaluate_static_value(lhs, receiver_expected)?;
        self.fold_numeric_call(
            left,
            name,
            NumericArguments::Infix(rhs),
            span,
            |probe, expr, ty| probe.evaluate_static_value(expr, Some(ty)),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn evaluate_static_integer_method(
        &mut self,
        receiver: &ast::Expr,
        name: &ast::Ident,
        navigation: ast::Navigation,
        type_args: &[ast::CallTypeArgument],
        args: &[ast::CallArgument],
        expected: Option<hir::TypeId>,
        span: ast::Span,
    ) -> Option<StaticValue> {
        if navigation != ast::Navigation::Direct || !type_args.is_empty() {
            return None;
        }
        let receiver_kind = match args {
            [] => self.select_static_integer_literal_receiver_kind(
                receiver, None, &name.text, expected, false,
            ),
            [argument] if matches!(argument.spread, ast::SpreadSyntax::Plain) => self
                .select_static_integer_literal_receiver_kind(
                    receiver,
                    Some(&argument.expression),
                    &name.text,
                    expected,
                    false,
                ),
            _ => None,
        };
        let receiver_expected = receiver_kind.map(|kind| self.integer_type(kind));
        let receiver = self.evaluate_static_value(receiver, receiver_expected)?;
        self.fold_numeric_call(
            receiver,
            name,
            NumericArguments::Method(args),
            span,
            |probe, expr, ty| probe.evaluate_static_value(expr, Some(ty)),
        )
    }
}
