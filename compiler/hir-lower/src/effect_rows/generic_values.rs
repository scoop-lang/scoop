//! Ordinary type parameters can stand for higher-order values. Use the
//! argument shapes selected by type checking, retaining a single consistent
//! refinement of each parameter for the call, including writes and results.
use super::*;

#[derive(Clone, Default)]
pub(super) struct UpperValues {
    // Constraint types are resolved before the declaration's row variables.
    pending: HashMap<hir::TypeParamId, ast::TypeRef>,
    values: HashMap<hir::TypeParamId, Value>,
    pub(super) owners: HashMap<hir::TypeParamId, TypeId>,
}

impl Lowerer {
    pub(crate) fn record_upper_value(
        &mut self,
        parameter: hir::TypeParamId,
        ty: TypeId,
        reference: &ast::TypeRef,
    ) {
        if !matches!(self.erased_value(ty), Value::Plain) {
            self.effect_rows.upper_values.owners.insert(parameter, ty);
            self.effect_rows
                .upper_values
                .pending
                .insert(parameter, reference.clone());
        }
    }

    pub(crate) fn resolve_nominal_upper_values(&mut self) {
        self.resolve_upper_values(&mut declarations::Binder::default());
    }

    pub(super) fn resolve_upper_values(&mut self, binder: &mut declarations::Binder) {
        if self.effect_rows.upper_values.pending.is_empty() {
            return;
        }
        let pending = self
            .type_params_in_scope
            .iter()
            .filter_map(|param| {
                self.effect_rows
                    .upper_values
                    .pending
                    .remove(&param.id)
                    .map(|ty| (param.id, ty))
            })
            .collect::<Vec<_>>();
        for (parameter, source) in pending {
            let view = self.effect_value(&source, binder, false);
            self.effect_rows.upper_values.values.insert(parameter, view);
        }
    }

    pub(super) fn upper_value(&self, ty: &ast::TypeRef) -> Option<&Value> {
        let ast::TypeRefKind::Named(name) = &ty.kind else {
            return None;
        };
        let param = self
            .type_params_in_scope
            .iter()
            .rev()
            .find(|p| p.name == name.text)?;
        self.parameter_value(param.id)
    }

    pub(super) fn parameter_value(&self, id: hir::TypeParamId) -> Option<&Value> {
        self.effect_rows.upper_values.values.get(&id)
    }
}

pub(super) struct GenericValues<'a> {
    pub(super) types: &'a [TypeId],
    pub(super) params: &'a [TypeId],
    pub(super) values: &'a [Value],
    pub(super) receiver: Option<&'a Value>,
    pub(super) explicit: Option<&'a Value>,
    pub(super) span: Span,
}

impl Walk<'_> {
    pub(super) fn apply_generic_values(
        &mut self,
        callee: hir::CallableTarget,
        values: &mut [Value],
        receiver: Option<&Value>,
        expr: &hir::Expr,
        contract: &mut Contract,
    ) {
        contract.bind_receiver(receiver);
        let Some((types, result, params)) = self.lower.generic_value_signature(callee) else {
            return;
        };
        let evaluation = expr.origin.concrete().evaluation.span;
        let origin = expr.origin.definition();
        let explicit = self
            .lower
            .effect_rows
            .type_arguments
            .get(&(origin.context, origin.span))
            .cloned();
        let site = GenericValues {
            types: &types,
            params: &params,
            values,
            receiver,
            explicit: explicit.as_ref(),
            span: evaluation,
        };
        if let Some(args) = self.apply_value_parameters(site, contract) {
            self.lower
                .apply_value_arguments(result, &mut contract.result, &args);
        }
        // The declared bound, not the concrete class's own type argument
        // order, determines the callback slots visible in the generic body.
        for ((&ty, formal), actual) in params
            .iter()
            .rev()
            .zip(contract.params.iter().rev())
            .zip(values.iter_mut().rev())
        {
            let hir::Type::Param(parameter) = self.lower.types[ty] else {
                continue;
            };
            if !matches!(formal, Value::Invariant(_)) {
                continue;
            }
            let index = parameter.into_raw() as usize;
            let Some(&from) = types.get(index) else {
                continue;
            };
            let Some(bound) = self.lower.parameter_owner(callee, parameter) else {
                continue;
            };
            let owner = self.lower.instantiate_ty(bound, &types);
            self.project_parent(from, owner, actual, evaluation);
            if let Some(Value::Group(given)) = &explicit
                && let Some(offset) = index.checked_sub(types.len().saturating_sub(given.len()))
                && let Some(value @ Value::Invariant(_)) = given.get(offset)
            {
                let mut selected = value.clone();
                self.project_parent(from, owner, &mut selected, evaluation);
                self.check_value(actual, &selected, evaluation);
            }
        }
    }

    pub(super) fn apply_value_parameters(
        &mut self,
        site: GenericValues<'_>,
        contract: &mut Contract,
    ) -> Option<Value> {
        let GenericValues {
            types,
            params,
            values,
            receiver,
            explicit,
            span,
        } = site;
        for (&ty, &access) in types.iter().zip(&contract.binding_access) {
            self.forward_binding_access(ty, access);
        }
        let mut projected: Vec<_> = types
            .iter()
            .map(|ty| self.lower.erased_value(*ty))
            .collect();
        if projected.iter().all(|v| v == &Value::Plain) {
            return None;
        }
        let supplied = match explicit {
            Some(Value::Group(args)) => args.as_slice(),
            _ => &[],
        };
        let offset = projected.len().saturating_sub(supplied.len());
        let mut inputs = vec![None; projected.len()];
        for (&ty, actual) in params.iter().rev().zip(values.iter().rev()) {
            self.lower
                .collect_generic_values(ty, actual, true, &mut inputs);
        }
        for (index, view) in projected.iter_mut().enumerate() {
            if matches!(view, Value::Plain) {
                continue;
            }
            // Owner parameters and explicit applications are fixed views,
            // never widened to accept a conflicting write.
            let explicit = index.checked_sub(offset).and_then(|i| supplied.get(i));
            let owner = receiver.map(|v| v.field(index));
            if let Some(fixed) = explicit
                .filter(|v| !matches!(v, Value::Plain))
                .or_else(|| owner.as_ref().filter(|v| !matches!(v, Value::Plain)))
            {
                *view = fixed.clone();
            } else if let Some(value) = inputs[index].take()
                && !matches!(value, Value::Plain)
            {
                // An inferred read may have to widen an input to the
                // callback contract guaranteed by the common binding.
                if !contract
                    .binding_access
                    .get(index)
                    .is_some_and(|a| a.read && value.fits(view))
                {
                    *view = value;
                }
            }
        }
        for ((&ty, view), &access) in types.iter().zip(&projected).zip(&contract.binding_access) {
            self.check_binding_access(ty, view, access, span);
        }
        let args = Value::Group(projected);
        for (&ty, expected) in params.iter().rev().zip(contract.params.iter_mut().rev()) {
            self.lower.apply_value_arguments(ty, expected, &args);
        }
        Some(args)
    }
}

impl Lowerer {
    pub(super) fn generic_value_signature(
        &self,
        callee: hir::CallableTarget,
    ) -> Option<(Vec<TypeId>, TypeId, Vec<TypeId>)> {
        let (types, result, params) = match callee {
            hir::CallableTarget::Local(hir::Callable::Function(_))
            | hir::CallableTarget::Dependency(_) => return None,
            hir::CallableTarget::Local(call) => {
                let id = self.callable_function_id(call);
                let f = &self.functions[id];
                (
                    self.effect_type_arguments(call),
                    f.return_ty,
                    f.params.iter().map(|p| p.ty).collect::<Vec<_>>(),
                )
            }
            hir::CallableTarget::Application(id) => {
                let app = &self.imported_generic_applications[id];
                let f = &self.imported_generic_templates[app.template]
                    .signature
                    .signature;
                let types = app.arguments.substitution(
                    &self.types,
                    &self.enum_applications,
                    &self.struct_applications,
                    &self.class_applications,
                    &self.interface_applications,
                );
                (types, f.return_ty, f.params.iter().map(|p| p.ty).collect())
            }
        };
        Some((types, result, params))
    }

    // A return can originate inside a tuple, in an element of a container,
    // or from a producer callback. A consumer is a postcondition, not a
    // source. All sources for T contribute even if one is a direct T.
    pub(super) fn collect_generic_values(
        &self,
        ty: TypeId,
        value: &Value,
        positive: bool,
        inputs: &mut [Option<Value>],
    ) {
        match &self.types[ty] {
            hir::Type::Param(i) => {
                if positive && let Some(slot) = inputs.get_mut(i.into_raw() as usize) {
                    *slot = Some(match slot.take() {
                        Some(old) => old.join(value).unwrap_or(Value::Plain),
                        None => value.clone(),
                    });
                }
            }
            hir::Type::Function(id) | hir::Type::FunPtr(id) | hir::Type::GcLeafFunPtr(id) => {
                let func = match value {
                    Value::Group(items) | Value::Invariant(items) => items.first(),
                    other => Some(other),
                };
                if let Some(Value::Function(c)) = func {
                    let f = &self.function_types[*id];
                    for (&param, arg) in f.parameters().zip(&c.params) {
                        self.collect_generic_values(param, arg, !positive, inputs);
                    }
                    self.collect_generic_values(f.return_type, &c.result, positive, inputs);
                }
            }
            hir::Type::Tuple(items) => {
                for (i, &t) in items.iter().enumerate() {
                    self.collect_generic_values(t, &value.field(i), positive, inputs);
                }
            }
            _ => {
                if let Some(app) = self.nominal_application(ty) {
                    for (i, &t) in app.arguments.iter().enumerate() {
                        self.collect_generic_values(t, &value.field(i), positive, inputs);
                    }
                }
            }
        }
    }
}
