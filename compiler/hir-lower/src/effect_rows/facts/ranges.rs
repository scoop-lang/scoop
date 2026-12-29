//! Follow the typed temporaries introduced for a for-loop. No name or
//! spelling of a range, iterator, array, or element is used here.
use super::*;
use conditions::Term;
use scoop_identity::{LocalValueSelector, SyntheticLocalRole};

fn method(expr: &Expr) -> Option<(hir::CallableTarget, &Expr, &[Expr])> {
    match &expr.kind {
        E::MethodCall {
            receiver,
            callee: hir::MethodCallee::Callable(target),
            args,
        } => Some((*target, receiver, args)),
        E::Call {
            callee,
            args,
            receiver: hir::SourceCallReceiver::Receiver { .. },
            ..
        } => {
            let (receiver, args) = args.split_first()?;
            Some((*callee, receiver, args))
        }
        _ => None,
    }
}

fn standard_operator(
    state: &Lowerer,
    target: hir::CallableTarget,
    receiver: TypeId,
    op: hir::OperatorKind,
) -> bool {
    match target {
        hir::CallableTarget::Local(call) => {
            let id = state.callable_function_id(call);
            state
                .signatures
                .get(&id)
                .is_some_and(|s| s.modifiers.operator == Some(op))
                && state
                    .function_files
                    .get(&id)
                    .is_some_and(|file| state.source_is_core(*file))
                && match op {
                    hir::OperatorKind::RangeUntil => state.function_has_intrinsic_owner(
                        id,
                        hir::IntrinsicTypeKind::Integer(hir::IntegerKind::SIGNED_64),
                    ),
                    hir::OperatorKind::Iterator => state.functions[id].method.is_some(),
                    _ => false,
                }
        }
        hir::CallableTarget::Dependency(id) => {
            let reference = state.imported_dependency_callables[id].reference();
            let Some(selected) = state
                .dependencies
                .as_ref()
                .and_then(|deps| deps.resolve_callable(reference))
            else {
                return false;
            };
            let record = selected.interface();
            let expected = match op {
                hir::OperatorKind::RangeUntil => hir::CallableOperatorV1::RangeUntil,
                hir::OperatorKind::Iterator => hir::CallableOperatorV1::Iterator,
                _ => return false,
            };
            record
                .owner()
                .nominal_owner()
                .is_some_and(|owner| Some(owner) == state.imported_nominal_owner(receiver))
                && record.effects().operator_role()
                    == hir::CallableOperatorRoleV1::Language(expected)
        }
        hir::CallableTarget::Application(_) => false,
    }
}

impl Analysis<'_> {
    pub(super) fn range_step(&self, state: &Lowerer, facts: &mut Facts, id: Local, value: &Expr) {
        if !matches!(
            self.locals[id].selector,
            LocalValueSelector::Synthetic {
                role: SyntheticLocalRole::DesugaredIterator,
                ..
            }
        ) {
            return;
        }
        if let E::Unwrap {
            operand,
            trap_on_none: false,
        } = &value.kind
            && let Some(option) = local(operand)
        {
            let array = facts.known.iter().find_map(|fact| match *fact {
                Fact::ElementOption(v, a) if v == facts.source(option) => Some(a),
                _ => None,
            });
            let Some(array) = array else { return };
            facts.add(Fact::Nonnegative(id));
            facts.add(Fact::BelowLength(id, array));
            return;
        }
        let Some((target, receiver, args)) = method(value) else {
            return;
        };
        if let [bound] = args
            && matches!(
                state.types[receiver.ty],
                hir::Type::Integer(hir::IntegerKind::SIGNED_64)
            )
            && receiver.ty == bound.ty
            && matches!(facts.term(receiver), Some(Term::Zero))
            && let Some(Term::Length(array)) = facts.term(bound)
            && !self.locals[array].mutable
            && standard_operator(state, target, receiver.ty, hir::OperatorKind::RangeUntil)
        {
            facts.add(Fact::Range(id, array));
        } else if args.is_empty()
            && let Some(source) = local(receiver)
        {
            let source = facts.source(source);
            let next = facts.known.iter().find_map(|fact| match *fact {
                Fact::Range(v, array)
                    if v == source
                        && standard_operator(
                            state,
                            target,
                            receiver.ty,
                            hir::OperatorKind::Iterator,
                        ) =>
                {
                    Some(Fact::Iterator(id, array))
                }
                Fact::Iterator(v, array) if v == source && state.as_option(value.ty).is_some() => {
                    Some(Fact::ElementOption(id, array))
                }
                _ => None,
            });
            if let Some(next) = next {
                facts.add(next);
            }
        }
    }
}
