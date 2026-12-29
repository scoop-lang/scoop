//! A structural call is checked against its declared row. Ordinary resolution
//! chooses the implementation first; its row cannot select a different member.
use super::*;
use hir::{MemberRequirementBindingValue as Binding, MemberRequirementId as Id};

#[derive(Default, Clone)]
pub(super) struct Requirements {
    // Ordinary type parameters are declared before the effect binders of
    // the same signature. Resolve each suffix once those binders are in scope.
    specs: HashMap<Id, ast::EffectSpec>,
    rows: HashMap<Id, Row>,
}

impl Lowerer {
    pub(crate) fn record_requirement_effects(&mut self, id: Id, effects: &ast::EffectSpec) {
        if effects.span.is_some() {
            self.effect_rows
                .requirements
                .specs
                .insert(id, effects.clone());
        }
    }

    pub(super) fn resolve_requirement_effects(&mut self, binder: &declarations::Binder) {
        if self.effect_rows.requirements.specs.is_empty() {
            return;
        }
        let ids = self
            .type_params_in_scope
            .iter()
            .flat_map(|p| p.requirements.iter().map(|r| r.id))
            .collect::<Vec<_>>();
        for id in ids {
            let Some(spec) = self.effect_rows.requirements.specs.remove(&id) else {
                continue;
            };
            let forbidden = spec
                .forbids
                .as_deref()
                .map(|set| self.fixed_effect_set(set))
                .unwrap_or_else(Fixed::empty);
            let row = if let Some(source) = spec.row.as_deref() {
                let row = self.resolve_effect_row(source, binder, false);
                if !row.intersect(&forbidden).is_empty() {
                    self.error(
                        DiagnosticCode::E1131,
                        source.span(),
                        "member requirement permits a forbidden effect".into(),
                    );
                }
                row
            } else {
                Row::all().minus(&forbidden)
            };
            self.effect_rows.requirements.rows.insert(id, row);
        }
    }

    fn requirement_row(&self, id: Id) -> Row {
        self.effect_rows
            .requirements
            .rows
            .get(&id)
            .cloned()
            .unwrap_or_else(Row::all)
    }

    pub(super) fn export_requirement_effects(
        &self,
        function: &hir::Function,
    ) -> Vec<wire::Row<TypeId>> {
        function
            .type_params()
            .into_iter()
            .flat_map(|p| &p.requirements)
            .map(|r| {
                self.requirement_row(r.id)
                    .export(|ty| *ty, |v| wire::Parameter(v.index))
            })
            .collect()
    }

    pub(super) fn import_requirement_effects(
        &mut self,
        template: hir::ImportedGenericCallableTemplateId,
        rows: &[wire::Row<TypeId>],
        span: Span,
    ) {
        let parameters = self.imported_generic_templates[template]
            .type_parameters
            .declarations();
        let ids = parameters
            .iter()
            .flat_map(|p| p.requirements.iter().map(|r| r.id))
            .collect::<Vec<_>>();
        if ids.len() != rows.len() {
            self.error(
                DiagnosticCode::E1403,
                span,
                "member requirement count differs from the published effect contract".into(),
            );
            return;
        }
        for (id, row) in ids.into_iter().zip(rows) {
            let row = Row::import(
                row,
                |ty| *ty,
                |p| Var {
                    owner: None,
                    index: p.0,
                },
            );
            self.effect_rows.requirements.rows.insert(id, row);
        }
    }
}

impl Walk<'_> {
    pub(super) fn member_call(&mut self, call: &hir::MemberRequirementCall, span: Span) -> Flow {
        let (before, values) = self.arguments(&call.arguments);
        let mut invocation = self.member_implementation(&call.binding, &values);
        if invocation.value == Value::Plain {
            invocation.value = self.lower.erased_value(call.contract.result);
        }
        if self.lower.is_nothing_ty(call.contract.result) {
            invocation.fall = Cond::never();
        }
        self.bind(call.result, invocation.value.clone(), span);
        before.then(invocation, self.mode)
    }

    fn member_implementation(&mut self, binding: &Binding, inputs: &[Value]) -> Flow {
        let (id, arguments) = match binding {
            Binding::Forwarded(source) => return Flow::effect(self.lower.requirement_row(*source)),
            Binding::Implementation {
                implementation,
                type_arguments,
            } => (*implementation, type_arguments),
        };
        // The plan includes selected defaults, dispatch and constructors. Its
        // locals belong to this call only, independent of the generic body.
        let plans = self.lower.member_requirement_implementations.clone();
        let plan = &plans[id];
        let mut member = Walk::new(
            self.lower,
            self.functions,
            &plan.body.locals,
            self.captures,
            self.mode,
            self.check,
        );
        for (&local, value) in plan.inputs.iter().zip(inputs) {
            member.values.insert(
                ValueSource::Local(member.locals[local].binding),
                value.clone(),
            );
        }
        let mut flow = member
            .block(&plan.body.statements)
            .then(member.expr(&plan.result), self.mode);
        self.edges.extend(member.edges);
        self.reads.extend(member.reads);
        if !arguments.is_empty() {
            flow.row = flow
                .row
                .resolve(|region| self.lower.instantiate_effect(region, arguments));
            flow.value = flow.value.instantiate_types(self.lower, arguments);
        }
        flow
    }

    /// An explicitly named member row can supply a positive input of its
    /// own. Rows with an existing callback source retain their postcondition.
    pub(super) fn member_constraints(
        &mut self,
        target: hir::CallableTarget,
        contract: &Contract,
    ) -> Vec<MemberConstraint> {
        use hir::{Callable, CallableTarget};
        if !self.check && contract.bounds.is_empty() {
            return Vec::new();
        }
        let requirements = match target {
            CallableTarget::Local(Callable::Generic(id)) => {
                &self.lower.instantiations[id].requirements
            }
            CallableTarget::Local(Callable::GenericMethod(id)) => {
                &self.lower.generic_method_applications[id].requirements
            }
            CallableTarget::Application(id) => {
                &self.lower.imported_generic_applications[id].requirements
            }
            _ => return Vec::new(),
        };
        if requirements.is_empty() {
            return Vec::new();
        }
        let requirements = requirements.clone();
        let types = match target {
            CallableTarget::Local(call) => self.lower.effect_type_arguments(call),
            CallableTarget::Application(id) => self.lower.imported_generic_applications[id]
                .arguments
                .substitution(
                    &self.lower.types,
                    &self.lower.enum_applications,
                    &self.lower.struct_applications,
                    &self.lower.class_applications,
                    &self.lower.interface_applications,
                ),
            CallableTarget::Dependency(_) => {
                unreachable!("a nongeneric dependency has no member bindings")
            }
        };
        let mut callbacks = Vec::new();
        for param in &contract.params {
            calls::positive_inputs(param, param, true, &mut callbacks);
        }
        let mut constraints = Vec::new();
        for requirement in requirements {
            let id = requirement.requirement;
            let formal = self
                .lower
                .requirement_row(id)
                .resolve(|region| self.lower.instantiate_effect(region, &types));
            if formal == Row::all() {
                continue;
            }
            let source = formal.parameters().copied().find(|p| {
                contract.bounds.get(p).is_some_and(|bound| {
                    formal == Row::param(*p).intersect(bound)
                        && !callbacks
                            .iter()
                            .any(|(_, row)| row.parameters().any(|q| q == p))
                })
            });
            if source.is_some() || self.check {
                let actual = self.member_implementation(&requirement.value, &[]).row;
                constraints.push(MemberConstraint {
                    id,
                    formal,
                    actual,
                    source,
                });
            }
        }
        constraints
    }

    pub(super) fn specialize_member_reference(
        &mut self,
        target: hir::CallableTarget,
        contract: &mut Contract,
        span: Span,
    ) {
        let constraints = self.member_constraints(target, contract);
        let mut inferred = Substitution::new();
        for member in &constraints {
            if let Some(p) = member.source {
                let row = inferred.entry(p).or_default();
                *row = row.union(&member.actual);
                contract.bounds.remove(&p);
            }
        }
        if !inferred.is_empty() {
            contract.row = contract.row.substitute(&inferred);
            contract.normal = contract.normal.substitute(&inferred);
            for param in &mut contract.params {
                *param = param.substitute(&inferred);
            }
            contract.result = contract.result.substitute(&inferred);
        }
        self.check_member_effects(&constraints, &inferred, span);
    }

    pub(super) fn check_member_effects(
        &mut self,
        constraints: &[MemberConstraint],
        inferred: &Substitution,
        span: Span,
    ) {
        if !self.check {
            return;
        }
        for MemberConstraint {
            id, formal, actual, ..
        } in constraints
        {
            let allowed = formal.substitute(inferred);
            let excess = actual.violations(&allowed);
            if !excess.is_empty() {
                let source = self.lower.declared_member_requirement(*id);
                let name = match &source.contract.call {
                    hir::RequiredCallKind::Method { name, .. } => name.as_str(),
                    hir::RequiredCallKind::Constructor => "constructor",
                };
                self.problem(
                    DiagnosticCode::E1133,
                    span,
                    format!(
                        "selected member `{name}` exceeds its required effect row by {}",
                        self.lower.describe_effects(&excess)
                    ),
                );
            }
        }
    }
}

pub(super) struct MemberConstraint {
    id: Id,
    pub(super) actual: Row,
    pub(super) formal: Row,
    pub(super) source: Option<Var>,
}
