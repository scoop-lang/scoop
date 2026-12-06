use super::*;

impl Lowerer {
    pub(crate) fn compiler_input_string(&mut self, source: &ast::Expr) -> Option<String> {
        let mut probe = self.clone();
        let value = probe.evaluate_const_expression(
            source,
            Some(self.string),
            self.current_file,
            &[],
            &[],
            &mut [],
            &mut Vec::new(),
        )?;
        let hir::HirConstantImage::String(value) = value.value else {
            return None;
        };
        *self = probe;
        Some(value)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn evaluate_const_input_call(
        &mut self,
        source: &ast::Expr,
        expected: Option<hir::TypeId>,
        file: usize,
        declarations: &[PendingConst<'_>],
        ordinary: &[PendingOrdinary<'_>],
        states: &mut [ConstState],
        stack: &mut Vec<usize>,
    ) -> Option<EvaluatedConst> {
        let span = source.span();
        let mut source = source.clone();
        let args = match &mut source {
            ast::Expr::Call(call) => &mut call.args,
            ast::Expr::MethodCall { args, .. } => args,
            _ => unreachable!("a const input call has a named callee"),
        };
        // Pending const properties are evaluated through the existing worklist
        // before ordinary overload resolution, preserving names and locations.
        for argument in args {
            let value = self.evaluate_const_expression(
                &argument.expression,
                None,
                file,
                declarations,
                ordinary,
                states,
                stack,
            )?;
            if let hir::ConstPropertyValue::String(value) = value.value {
                argument.expression = ast::Expr::StringLiteral {
                    value,
                    span: argument.expression.span(),
                };
            }
        }
        let previous = self
            .constant_call_context
            .replace(crate::expr::ConstantCallContext {
                file: self.current_file,
                span,
                intrinsic: None,
            });
        let mut statements = Vec::new();
        let expression = self.lower_expr(&source, &mut statements, expected);
        let context = std::mem::replace(&mut self.constant_call_context, previous)
            .expect("constant call resolution retains its context");
        let expression = expression?;
        if !matches!(
            context.intrinsic,
            Some(
                hir::IntrinsicFunctionKind::CompileEnv
                    | hir::IntrinsicFunctionKind::IncludeStr
                    | hir::IntrinsicFunctionKind::IncludeBytes
            )
        ) || !statements.is_empty()
        {
            self.error(scoop_source::DiagnosticCode::E1518, span, "const initializer calls must select a compiler input intrinsic; ordinary functions and constructors are not constant expressions".into());
            return None;
        }
        let value = self
            .expression_constant(&expression)
            .expect("compiler input intrinsics produce constant values");
        Some(EvaluatedConst {
            value,
            ty: expression.ty,
        })
    }
}
