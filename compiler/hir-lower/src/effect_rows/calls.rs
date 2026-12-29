use super::*;
use crate::imported_generics::PreparedImportedCallableSource;
use hir::ImportedCallableSource;

#[derive(Clone, Copy)]
pub(super) struct Selection {
    pub(super) target: hir::CallableTarget,
    pub(super) via_slot: bool,
    pub(super) widened_normal: bool,
}

impl Contract {
    fn unknown(row: Row) -> Self {
        Self {
            row,
            normal: Cond::always(),
            params: vec![],
            receiver_rows: 0,
            binding_access: Vec::new(),
            bounds: BTreeMap::new(),
            result: Value::Plain,
        }
    }
}

impl Lowerer {
    pub(super) fn effect_type_arguments(&self, call: hir::Callable) -> Vec<TypeId> {
        match call {
            hir::Callable::Function(_) => Vec::new(),
            hir::Callable::Generic(id) => self.instantiations[id].type_args.clone(),
            hir::Callable::Method(id) => self
                .method_owner_arguments(self.method_applications[id].owner)
                .to_vec(),
            hir::Callable::GenericMethod(id) => {
                let app = &self.generic_method_applications[id];
                use hir::{GenericMethodOwner as G, MethodOwnerApplication as O};
                let owner = match app.owner {
                    G::Class(c) => O::Class(c),
                    G::Struct(s) => O::Struct(s),
                    G::Enum(e) => O::Enum(e),
                    G::Object(o) => O::Object(o),
                };
                self.method_owner_arguments(owner)
                    .iter()
                    .chain(app.method_arguments.iter())
                    .copied()
                    .collect()
            }
        }
    }

    pub(super) fn import_effects(
        &mut self,
        record: Option<wire::SignatureContract<scoop_identity::SignatureTypeKey>>,
        bindings: &crate::imported_core::ImportedTypeBindings,
        span: Span,
    ) -> Contract {
        self.import_callable_effects(record, bindings, span, None)
    }

    fn import_callable_effects(
        &mut self,
        record: Option<wire::SignatureContract<scoop_identity::SignatureTypeKey>>,
        bindings: &crate::imported_core::ImportedTypeBindings,
        span: Span,
        template: Option<hir::ImportedGenericCallableTemplateId>,
    ) -> Contract {
        let Some(record) = record else {
            return Contract::unknown(Row::all());
        };
        match record.try_map(|key| self.imported_signature_type_with_bindings(key, bindings)) {
            Ok(contract) => {
                if let Some(template) = template {
                    self.import_requirement_effects(template, &contract.requirements, span);
                }
                let contract = Contract::import(&contract);
                if bindings.is_empty() {
                    contract
                } else {
                    contract.resolve_bound_types(self, &[])
                }
            }
            Err(err) => {
                self.error(
                    DiagnosticCode::E1403,
                    span,
                    format!("cannot resolve imported effect label: {err:?}"),
                );
                Contract::unknown(Row::all())
            }
        }
    }

    pub(super) fn applied_effect_contract(
        &mut self,
        id: hir::ImportedGenericCallableApplicationId,
        span: Span,
    ) -> Contract {
        let app = &self.imported_generic_applications[id];
        let args = app.arguments.substitution(
            &self.types,
            &self.enum_applications,
            &self.struct_applications,
            &self.class_applications,
            &self.interface_applications,
        );
        let template = app.template;
        self.template_contract(template, span)
            .instantiate_types(self, &args)
    }

    pub(super) fn dependency_contract(
        &mut self,
        id: hir::ImportedDependencyCallableUseId,
        span: Span,
    ) -> Contract {
        if let Some(c) = self.effect_rows.imported.get(&id) {
            return c.clone();
        }
        let reference = self.imported_dependency_callables[id].reference();
        let selected = self
            .dependencies
            .as_ref()
            .and_then(|d| d.resolve_callable(reference))
            .expect("dependency reference chosen by HIR");
        let record = selected.interface();
        let effect = record.effect_contract().cloned();
        let constructor = matches!(
            record.declaration(),
            scoop_identity::CallableTemplateOrigin::Constructor(_)
        );
        let contract = if constructor && effect.is_none() {
            Contract::unknown(Row::empty())
        } else {
            self.import_effects(
                effect,
                &crate::imported_core::ImportedTypeBindings::new(),
                span,
            )
        };
        self.effect_rows.imported.insert(id, contract.clone());
        contract
    }

    pub(super) fn template_contract(
        &mut self,
        id: hir::ImportedGenericCallableTemplateId,
        span: Span,
    ) -> Contract {
        if let Some(c) = self.effect_rows.templates.get(&id) {
            return c.clone();
        }
        let template = &self.imported_generic_templates[id];
        // Lexical templates only carry substitution slots. Their enclosing
        // declaration has already resolved structural member requirements.
        let (effect, declaration) = match &template.source {
            PreparedImportedCallableSource::Declaration(declaration) => {
                (declaration.interface().effect_contract().cloned(), Some(id))
            }
            PreparedImportedCallableSource::Body(body) => {
                (body.body().lexical_effects().cloned(), None)
            }
            PreparedImportedCallableSource::InitializationEnsure => (None, None),
        };
        let bindings = template.bindings.clone();
        let contract = self.import_callable_effects(effect, &bindings, span, declaration);
        self.effect_rows.templates.insert(id, contract.clone());
        contract
    }
}

impl Walk<'_> {
    pub(super) fn target(
        &mut self,
        target: hir::CallableTarget,
        direct_super: bool,
        span: Span,
    ) -> (Contract, Selection) {
        let (mut contract, virtual_call) = match target {
            hir::CallableTarget::Local(call) => {
                let id = self.lower.callable_function_id(call);
                self.edges.insert(Node::Function(id));
                let args = self.lower.effect_type_arguments(call);
                let virtual_call = self.lower.functions[id].method.is_some_and(|method| {
                    matches!(
                        method.dispatch,
                        hir::MethodDispatch::Virtual(_) | hir::MethodDispatch::Interface(_)
                    )
                });
                (
                    self.functions[&Node::Function(id)].instantiate_types(self.lower, &args),
                    virtual_call,
                )
            }
            hir::CallableTarget::Dependency(id) => (
                self.lower.dependency_contract(id, span),
                self.lower.imported_dependency_callables[id].dispatch()
                    != hir::ImportedDependencyDispatch::Direct,
            ),
            hir::CallableTarget::Application(id) => {
                let app = &self.lower.imported_generic_applications[id];
                let virtual_call = matches!(
                    self.lower.imported_generic_templates[app.template].declaration,
                    hir::ImportedCallableTemplateOrigin::Nominal {
                        dispatch: hir::DeclaredMethodDispatch::Virtual(_)
                            | hir::DeclaredMethodDispatch::Interface(_),
                        ..
                    }
                );
                (self.lower.applied_effect_contract(id, span), virtual_call)
            }
        };
        let via_slot = virtual_call && !direct_super;
        // A subclass can replace the entire method. An inherited virtual
        // family has no binding between a base field and that replacement.
        if via_slot
            && contract.receiver_rows != 0
            && let Some(owner) = self.lower.method_effect_owner(target)
            && let hir::Type::Class(id) = self.lower.types[owner]
            && self
                .lower
                .class_definition(self.lower.class_applications[id].template)
                .modifier
                != hir::ClassModifier::Final
        {
            contract.bind_receiver(None);
        }
        let widened_normal = via_slot && !contract.normal.is_always();
        if via_slot {
            contract.normal = Cond::always();
        }
        (
            contract,
            Selection {
                target,
                via_slot,
                widened_normal,
            },
        )
    }

    pub(super) fn invoke(&mut self, contract: &Contract, args: &[Value], span: Span) -> Flow {
        self.invoke_selected(None, contract, args, span)
    }

    pub(super) fn invoke_selected(
        &mut self,
        callee: Option<Selection>,
        contract: &Contract,
        args: &[Value],
        span: Span,
    ) -> Flow {
        // Only positive occurrences are sources. Reverse obligations are
        // evaluated against the single solution, never fed back as evidence.
        self.observe_callback_inputs(args, &contract.params);
        let mut inferred = Substitution::new();
        let members = callee
            .map(|c| self.member_constraints(c.target, contract))
            .unwrap_or_default();
        let mut failed = false;
        if !contract.bounds.is_empty() {
            let mut inputs = Vec::new();
            for (actual, formal) in args.iter().zip(&contract.params) {
                positive_inputs(actual, formal, true, &mut inputs);
            }
            for member in &members {
                if member.source.is_some() {
                    inputs.push((member.actual.clone(), member.formal.clone()));
                }
            }
            let (solution, error) = algebra::infer(&contract.bounds, &inputs);
            inferred = solution;
            if self.check
                && let Some(error) = error
            {
                use algebra::InferenceError::*;
                let text = match error {
                    Conflict { labels, input } => format!(
                        "callback has effects outside the permitted row at positive input {}: {}",
                        input + 1,
                        self.lower.describe_effects(&labels)
                    ),
                    Postcheck { labels, input } => {
                        let (actual, formal) = &inputs[input];
                        let required = formal.substitute(&inferred);
                        let describe = |r: &Row| {
                            r.describe(
                                |t| self.lower.type_name(*t),
                                |p| format!("E{}", p.index + 1),
                            )
                        };
                        format!(
                            "inferred effect arguments fail the inclusion check at positive input {}: {} is not included in {} (excess {})",
                            input + 1,
                            describe(actual),
                            describe(&required),
                            self.lower.describe_effects(&labels)
                        )
                    }
                    Ambiguous {
                        labels,
                        input,
                        candidates,
                    } => format!(
                        "ambiguous effect row arguments for {} at positive input {} (candidates {})",
                        self.lower.describe_effects(&labels),
                        input + 1,
                        candidates
                            .iter()
                            .map(|p| format!("E{}", p.index + 1))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                    Missing(v) => format!(
                        "cannot infer effect parameter {} from a positive input",
                        v.index + 1
                    ),
                    Unproven { input } => format!(
                        "cannot prove generic effect row inclusion at positive input {}",
                        input + 1
                    ),
                };
                self.problem(DiagnosticCode::E1133, span, text);
                failed = true;
            }
        }
        if self.check && !failed {
            self.check_member_effects(&members, &inferred, span);
            for (actual, formal) in args.iter().zip(&contract.params) {
                let target = formal.substitute(&inferred);
                self.check_value(actual, &target, span);
            }
        }
        let mut result = Flow::effect(contract.row.substitute(&inferred));
        self.record_call(&mut result, callee, span, &contract.row, &inferred);
        result.fall = contract.normal.substitute(&inferred);
        result.value = contract.result.substitute(&inferred);
        result
    }
}

pub(super) fn positive_inputs(
    actual: &Value,
    formal: &Value,
    positive: bool,
    out: &mut Vec<(Row, Row)>,
) {
    match (actual, formal) {
        // A Nothing expression (also the absent payload of None) has no
        // callable delivery. It still supplies the empty lower bound at
        // every positive occurrence, without hiding other arguments.
        (a, Value::Instance(base, rows)) => {
            if positive {
                for (i, row) in rows.iter().enumerate() {
                    out.push((a.instance_row(i), row.clone()));
                }
            }
            positive_inputs(a.arguments(), base, positive, out);
        }
        (Value::Bottom, Value::Function(b)) => {
            if positive {
                out.push((Row::empty(), b.row.clone()));
            }
            for q in &b.params {
                positive_inputs(actual, q, !positive, out);
            }
            positive_inputs(actual, &b.result, positive, out);
        }
        (Value::Bottom, Value::Group(b)) => {
            for q in b {
                positive_inputs(actual, q, positive, out);
            }
        }
        (Value::Function(a), Value::Function(b)) => {
            if positive {
                out.push((a.row.clone(), b.row.clone()));
            }
            for (p, q) in a.params.iter().zip(&b.params) {
                positive_inputs(p, q, !positive, out);
            }
            positive_inputs(&a.result, &b.result, positive, out);
        }
        (Value::Group(a), Value::Group(b)) => {
            for (p, q) in a.iter().zip(b) {
                positive_inputs(p, q, positive, out);
            }
        }
        _ => {}
    }
}
