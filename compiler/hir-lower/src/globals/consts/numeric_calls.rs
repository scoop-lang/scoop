//! Bind a numeric intrinsic in the current constant evaluation or speculative static initializer.
use super::floating_values::{convert_float, float_to_integer, integer_to_float};
use super::integer_values::{convert_integer_constant, evaluate_integer_pair, integer_rhs_kind};
use super::*;
use crate::call_resolution::arguments::{
    ArgumentShape, ArgumentShapeFailure, CandidateArgumentMap, ParameterCalling, ParameterShape,
    ReceiverInput,
};
use crate::call_resolution::candidates::ArgumentMode;
use hir::ConstPropertyValue as Value;
use scoop_identity::FloatConversion;
use scoop_source::DiagnosticCode as C;

pub(in crate::globals) enum NumericArguments<'a> {
    Method(&'a [ast::CallArgument]),
    Infix(&'a ast::Expr),
}

pub(super) fn bind_arguments(
    parameters: &[String],
    arguments: &[ast::CallArgument],
) -> Result<(), ArgumentShapeFailure> {
    let parameters = parameters
        .iter()
        .map(|name| ParameterShape {
            name,
            calling: ParameterCalling::<()>::Required,
        })
        .collect::<Vec<_>>();
    let shapes = arguments
        .iter()
        .map(ArgumentShape::from)
        .collect::<Vec<_>>();
    CandidateArgumentMap::map(
        &parameters,
        ArgumentMode::Mixed,
        &shapes,
        ReceiverInput::Present,
    )?;
    Ok(())
}

fn failure_span(
    error: &ArgumentShapeFailure,
    args: &[ast::CallArgument],
    call: ast::Span,
) -> ast::Span {
    match error {
        ArgumentShapeFailure::UnknownName { source, .. }
        | ArgumentShapeFailure::DuplicateParameter { source, .. } => {
            let arg = &args[source.index()];
            match &arg.name {
                ast::CallArgumentName::Named(name) => name.span,
                _ => arg.span,
            }
        }
        ArgumentShapeFailure::SpreadForRegular { source, .. } => {
            match args[source.index()].spread {
                ast::SpreadSyntax::Spread(span) => span,
                _ => args[source.index()].span,
            }
        }
        _ => call,
    }
}

enum Operation {
    Integer(hir::IntegerOperator),
    ConvertInteger(hir::IntegerKind),
    Float(hir::FloatIntrinsicKind),
}

impl Lowerer {
    pub(in crate::globals) fn fold_numeric_call(
        &mut self,
        receiver: EvaluatedConst,
        name: &ast::Ident,
        args: NumericArguments<'_>,
        span: ast::Span,
        operand: impl FnOnce(&mut Self, &ast::Expr, hir::TypeId) -> Option<EvaluatedConst>,
    ) -> Option<EvaluatedConst> {
        let (operation, callable, parameters, infix) = if let Some(resolved) =
            self.resolve_const_float_intrinsic(receiver.ty, &name.text)
        {
            (
                Operation::Float(resolved.kind),
                resolved.callable,
                resolved.parameters,
                false,
            )
        } else if let hir::Type::Integer(kind) = self.types[receiver.ty]
            && let Some(resolved) = self.resolve_const_integer_intrinsic(kind, &name.text)
        {
            let operation = match resolved.kind {
                ConstIntegerIntrinsicKind::NoGcOperation(operation) => {
                    Operation::Integer(hir::IntegerOperation::NoGc { kind, operation }.classify())
                }
                ConstIntegerIntrinsicKind::ManagedDivRem(operation) => Operation::Integer(
                    hir::IntegerOperation::Managed { kind, operation }.classify(),
                ),
                ConstIntegerIntrinsicKind::Conversion(target) => Operation::ConvertInteger(target),
            };
            (
                operation,
                resolved.callable,
                resolved.parameters,
                resolved.is_infix,
            )
        } else {
            self.error(
                C::E1518,
                name.span,
                format!(
                    "no constant numeric intrinsic named `{}` for {}",
                    name.text,
                    self.type_name(receiver.ty)
                ),
            );
            return None;
        };
        let rhs = match args {
            NumericArguments::Infix(right)
                if infix
                    && matches!(
                        operation,
                        Operation::Integer(hir::IntegerOperator::Binary(_))
                    ) =>
            {
                Some(right)
            }
            NumericArguments::Infix(_) => {
                self.error(
                    C::E1518,
                    name.span,
                    "const infix call did not resolve to a typed core integer infix intrinsic"
                        .into(),
                );
                return None;
            }
            NumericArguments::Method(arguments) => {
                if let Err(error) = bind_arguments(&parameters, arguments) {
                    self.error(
                        error.code(),
                        failure_span(&error, arguments, span),
                        format!("`{}` {}", name.text, error.describe()),
                    );
                    return None;
                }
                match arguments {
                    [] => None,
                    [argument] => Some(&argument.expression),
                    _ => return self.invalid_numeric_binding(span),
                }
            }
        };
        let mut parameter_type = None;
        let right = |lowerer: &mut Self, expr: &ast::Expr, ty| {
            parameter_type = Some(ty);
            let value = operand(lowerer, expr, ty)?;
            if !lowerer.types_equal(ty, value.ty) {
                lowerer.error(
                    C::E0501,
                    expr.span(),
                    format!(
                        "constant intrinsic expected {}, found {}",
                        lowerer.type_name(ty),
                        lowerer.type_name(value.ty)
                    ),
                );
                return None;
            }
            Some(value.value)
        };
        let value = match (operation, receiver.value, rhs) {
            (Operation::Integer(hir::IntegerOperator::Unary(op)), Value::Integer(value), None) => {
                Value::Integer(evaluate_integer_unary(op, value))
            }
            (
                Operation::Integer(hir::IntegerOperator::Binary(op)),
                Value::Integer(lhs),
                Some(expr),
            ) => {
                let ty = self.integer_type(integer_rhs_kind(op, lhs.kind()));
                let Value::Integer(rhs) = right(self, expr, ty)? else {
                    return self.invalid_numeric_binding(span);
                };
                match evaluate_integer_pair(op, lhs, rhs) {
                    IntegerBinaryResult::Value(value) => value,
                    IntegerBinaryResult::DivisionByZero => {
                        self.error(
                            C::E1519,
                            span,
                            "division by zero in const initializer".into(),
                        );
                        return None;
                    }
                    IntegerBinaryResult::Unsupported => return self.invalid_numeric_binding(span),
                }
            }
            (Operation::ConvertInteger(target), Value::Integer(value), None) => {
                Value::Integer(convert_integer_constant(value, target))
            }
            (
                Operation::Float(hir::FloatIntrinsicKind::Unary { operation, .. }),
                Value::Float(value),
                None,
            ) => evaluate_float_unary(operation, value),
            (
                Operation::Float(hir::FloatIntrinsicKind::Binary { operation, .. }),
                Value::Float(lhs),
                Some(expr),
            ) => {
                let Value::Float(rhs) = right(self, expr, receiver.ty)? else {
                    return self.invalid_numeric_binding(span);
                };
                evaluate_float_binary(operation, lhs, rhs)
            }
            (Operation::Float(hir::FloatIntrinsicKind::Conversion(conversion)), value, None) => {
                match (conversion, value) {
                    (FloatConversion::FromInteger { source, target }, Value::Integer(value))
                        if value.kind() == source =>
                    {
                        integer_to_float(value, target)
                    }
                    (FloatConversion::ToInteger { source, target }, Value::Float(value))
                        if value.kind() == source =>
                    {
                        float_to_integer(value, target)
                    }
                    (FloatConversion::BetweenFloats { source, target }, Value::Float(value))
                        if value.kind() == source =>
                    {
                        convert_float(value, target)
                    }
                    _ => return self.invalid_numeric_binding(span),
                }
            }
            _ => return self.invalid_numeric_binding(span),
        };
        let ty = self.numeric_const_result_type(&value)?;
        self.observe_constant_intrinsic(span, callable, &parameters, parameter_type, ty);
        Some(EvaluatedConst { value, ty })
    }

    fn invalid_numeric_binding(&mut self, span: ast::Span) -> Option<EvaluatedConst> {
        self.error(
            C::ICE0501,
            span,
            "bound core numeric declaration disagrees with its intrinsic operation".into(),
        );
        None
    }
}
