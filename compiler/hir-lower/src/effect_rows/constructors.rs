//! Constructors execute several independent HIR regions. Each region has its
//! own local arena, but their effects, normal exits and dependencies compose
//! in the same order as the constructor's initialization plan.
use super::declarations::Binder;
use super::*;
use hir::{ConstructorApplicationRef as Application, SourceContextConstructor as Constructor};

#[derive(Clone, Default)]
pub(crate) struct Constructors {
    pub(super) declarations: HashMap<Constructor, Declaration>,
    pub(crate) exports: HashMap<Constructor, wire::Contract<TypeId>>,
}

#[derive(Default)]
pub(crate) struct ConstructorInputs {
    pub(super) params: Vec<Value>,
    pub(super) bounds: BTreeMap<Var, Fixed>,
}

impl Lowerer {
    fn constructor_effect_source(
        &self,
        target: Application,
    ) -> (
        Result<Constructor, hir::ImportedConstructorTemplateId>,
        Vec<TypeId>,
    ) {
        match target {
            Application::Class(id) => {
                let app = &self.class_constructor_applications[id];
                let source = match app.constructor {
                    hir::ClassConstructorDefinition::Local(id) => Ok(Constructor::Class(id)),
                    hir::ClassConstructorDefinition::Template(id) => Err(id),
                };
                (source, self.class_applications[app.owner].arguments.clone())
            }
            Application::Struct(id) => {
                let app = &self.struct_constructor_applications[id];
                let source = match app.constructor {
                    hir::StructConstructorDefinition::Local(id) => Ok(Constructor::Struct(id)),
                    hir::StructConstructorDefinition::Template(id) => Err(id),
                };
                (
                    source,
                    self.struct_applications[app.owner].arguments.clone(),
                )
            }
        }
    }

    fn import_constructor_effects(
        &mut self,
        id: hir::ImportedConstructorTemplateId,
        span: Span,
    ) -> Contract {
        use hir::ImportedCallableSource;
        let template = &self.imported_constructor_templates[id];
        let record = template.source.interface().effect_contract().cloned();
        let bindings = template.bindings.clone();
        self.import_effects(record, &bindings, span)
    }

    pub(super) fn constructor_inputs(
        &mut self,
        target: Application,
        span: Span,
    ) -> ConstructorInputs {
        let (source, types) = self.constructor_effect_source(target);
        let (params, bounds) = match source {
            Ok(id) => {
                let Some(declaration) = self.effect_rows.constructors.declarations.get(&id) else {
                    return ConstructorInputs::default();
                };
                (declaration.params.clone(), declaration.bounds.clone())
            }
            Err(id) => {
                let contract = self.import_constructor_effects(id, span);
                (contract.params, contract.bounds)
            }
        };
        ConstructorInputs {
            params: params
                .into_iter()
                .map(|param| param.instantiate_types(self, &types))
                .collect(),
            bounds: bounds
                .into_iter()
                .map(|(v, mask)| {
                    (
                        v,
                        mask.resolve(|region| self.instantiate_effect(region, &types)),
                    )
                })
                .collect(),
        }
    }

    pub(crate) fn constructor_reference_inputs(&mut self, call: &hir::Expr) -> ConstructorInputs {
        match call.kind {
            hir::ExprKind::ClassInit { constructor, .. } => {
                self.constructor_inputs(Application::Class(constructor), call.span)
            }
            hir::ExprKind::StructInit { constructor, .. } => {
                self.constructor_inputs(Application::Struct(constructor), call.span)
            }
            hir::ExprKind::Call {
                callee: hir::CallableTarget::Dependency(id),
                ..
            } => {
                let contract = self.dependency_contract(id, call.span);
                ConstructorInputs {
                    params: contract.params,
                    bounds: contract.bounds,
                }
            }
            _ => ConstructorInputs::default(),
        }
    }

    pub(crate) fn resolve_constructor_effects<'a>(
        &mut self,
        id: Constructor,
        parameters: impl Iterator<Item = &'a ast::TypeRef>,
        spec: &ast::EffectSpec,
        span: Span,
    ) {
        let mut binder = Binder::default();
        let params = parameters
            .map(|ty| self.effect_value(ty, &mut binder, true))
            .collect();
        let open =
            matches!(spec.row.as_deref(), Some(ast::EffectRow::Set(set)) if set.open.is_some());
        let specified = spec
            .row
            .as_deref()
            .map(|row| self.resolve_effect_row(row, &binder, true));
        let forbidden = spec
            .forbids
            .as_deref()
            .map(|set| self.fixed_effect_set(set))
            .unwrap_or_else(Fixed::empty);
        let span = spec
            .row
            .as_deref()
            .map(|row| row.span())
            .or_else(|| spec.forbids.as_deref().map(|set| set.span))
            .unwrap_or(span);
        self.effect_rows.constructors.declarations.insert(
            id,
            Declaration {
                params,
                bounds: binder.bounds,
                names: binder.names,
                result: None,
                open,
                specified,
                forbidden,
                span,
            },
        );
    }

    pub(super) fn analyze_constructor(
        &mut self,
        key: Constructor,
        functions: &Contracts,
        captures: &Environment,
        mode: Mode,
        check: bool,
    ) -> Analysis {
        let locals = la_arena::Arena::new();
        let mut walk = Walk::new(self, functions, &locals, captures, mode, check);
        let (declaration, flow) = match key {
            Constructor::Class(id) => {
                let constructors = walk.lower.class_constructors.clone();
                let constructor = &constructors[id];
                walk.lower.current_file = constructor.origin.file as usize;
                let declaration =
                    walk.enter_constructor(key, &constructor.parameters, constructor.span);
                let flow = walk.class_initialization(
                    constructor.owner,
                    &constructor.kind,
                    constructor.span,
                );
                (declaration, flow)
            }
            Constructor::Struct(id) => {
                let constructors = walk.lower.struct_constructors.clone();
                let constructor = &constructors[id];
                walk.lower.current_file = constructor.origin.file as usize;
                let declaration =
                    walk.enter_constructor(key, &constructor.parameters, constructor.span);
                let flow = match &constructor.kind {
                    hir::StructConstructorKind::Primary => Flow::pure(),
                    hir::StructConstructorKind::Secondary {
                        delegation, body, ..
                    } => walk
                        .delegate(
                            Application::Struct(delegation.target),
                            &delegation.arguments,
                            None,
                            constructor.span,
                        )
                        .then(walk.constructor_body(body), mode),
                };
                (declaration, flow)
            }
        };
        walk.finish_constructor(key, declaration, flow)
    }
}

impl Walk<'_> {
    fn enter_constructor(
        &mut self,
        id: Constructor,
        params: &[hir::ConstructorParameter],
        span: Span,
    ) -> Declaration {
        let declaration = self
            .lower
            .effect_rows
            .constructors
            .declarations
            .get(&id)
            .cloned()
            .unwrap_or_else(|| Declaration {
                params: params
                    .iter()
                    .map(|p| self.lower.erased_value(p.ty))
                    .collect(),
                bounds: BTreeMap::new(),
                names: HashMap::new(),
                result: None,
                open: false,
                specified: None,
                forbidden: Fixed::empty(),
                span,
            });
        for (parameter, value) in params.iter().zip(&declaration.params) {
            self.values
                .insert(ValueSource::Local(parameter.binding), value.clone());
            self.constructor_params.insert(parameter.id, value.clone());
        }
        declaration
    }

    fn finish_constructor(mut self, key: Constructor, decl: Declaration, flow: Flow) -> Analysis {
        let closed = decl.specified.is_some() && !decl.open;
        let row = match decl.specified {
            Some(row) if decl.open => row.union(&flow.row),
            Some(row) => {
                if self.check
                    && let excess = flow.row.violations(&row)
                    && !excess.is_empty()
                {
                    self.problem(
                        DiagnosticCode::E1131,
                        decl.span,
                        format!(
                            "constructor effect row does not cover {}",
                            self.lower.describe_effects(&excess)
                        ),
                    );
                }
                row
            }
            None => flow.row,
        };
        if self.check
            && let forbidden = self.functions[&Node::Constructor(key)]
                .row
                .intersect(&decl.forbidden)
                .max()
            && !forbidden.is_empty()
        {
            self.problem(
                DiagnosticCode::E1131,
                decl.span,
                format!(
                    "constructor may propagate forbidden effects {}",
                    self.lower.describe_effects(&forbidden)
                ),
            );
        }
        let normal = if closed {
            Cond::always()
        } else {
            flow.returns
                .into_iter()
                .fold(flow.fall, |normal, (condition, _)| normal.or(&condition))
        };
        let contract = Contract {
            receiver_rows: 0,
            binding_access: self.binding_access,
            row,
            normal,
            result: self.lower.construction_result(key, &decl.params),
            params: decl.params,
            bounds: decl.bounds,
        };
        Analysis {
            contract,
            values: self.values,
            dependencies: self.edges,
            captures: self.reads,
        }
    }

    pub(super) fn constructor_param(&self, id: hir::ConstructorParamId) -> Value {
        self.constructor_params
            .get(&id)
            .cloned()
            .unwrap_or(Value::Plain)
    }

    fn region(
        &mut self,
        locals: &la_arena::Arena<hir::Local>,
        visit: impl FnOnce(&mut Walk<'_>) -> Flow,
    ) -> Flow {
        let mut inner = Walk::new(
            self.lower,
            self.functions,
            locals,
            self.captures,
            self.mode,
            self.check,
        );
        inner.values.clone_from(&self.values);
        inner
            .constructor_params
            .clone_from(&self.constructor_params);
        let flow = visit(&mut inner);
        self.values.extend(inner.values);
        self.edges.extend(inner.edges);
        self.reads.extend(inner.reads);
        for (index, access) in inner.binding_access.into_iter().enumerate() {
            self.merge_binding_access(index, access);
        }
        flow
    }

    fn constructor_body(&mut self, body: &hir::Body) -> Flow {
        self.region(&body.locals, |walk| walk.block(&body.statements))
    }

    fn delegate(
        &mut self,
        target: Application,
        arguments: &hir::ConstructorArguments,
        inherited: Option<&Value>,
        span: Span,
    ) -> Flow {
        self.region(&arguments.locals, |walk| {
            walk.prefix(&arguments.statements, &arguments.args).then(
                walk.constructor(target, &arguments.args, span, inherited),
                walk.mode,
            )
        })
    }

    fn class_initialization(
        &mut self,
        owner: hir::ClassId,
        kind: &hir::ClassConstructorKind,
        span: Span,
    ) -> Flow {
        match kind {
            hir::ClassConstructorKind::Primary {
                base,
                primary_stores,
                common_initialization,
            } => {
                let base = self.initialize_base(owner, base, span);
                for store in primary_stores {
                    let actual = self.constructor_param(store.parameter);
                    let expected = self.initializing_field_value(store.field);
                    self.check_value(&actual, &expected, store.span);
                }
                base.then(self.common_initialization(common_initialization), self.mode)
            }
            hir::ClassConstructorKind::Secondary { delegation, body } => {
                let delegated = match delegation {
                    hir::ClassSecondaryDelegation::This { target, arguments } => {
                        self.delegate(Application::Class(*target), arguments, None, span)
                    }
                    hir::ClassSecondaryDelegation::Terminal {
                        base,
                        common_initialization,
                    } => self
                        .initialize_base(owner, base, span)
                        .then(self.common_initialization(common_initialization), self.mode),
                };
                delegated.then(self.constructor_body(body), self.mode)
            }
        }
    }

    fn common_initialization(&mut self, steps: &[hir::ClassInitializationStep]) -> Flow {
        let mut flow = Flow::pure();
        for step in steps {
            let next = match step {
                hir::ClassInitializationStep::Field {
                    field,
                    initializer,
                    span,
                } => {
                    let init = self.region(&initializer.locals, |walk| {
                        walk.prefix(
                            &initializer.statements,
                            std::slice::from_ref(&initializer.value),
                        )
                        .then(walk.expr(&initializer.value), walk.mode)
                    });
                    if !self.infer_field_initializer(*field, &init.value, *span) {
                        let expected = self.initializing_field_value(*field);
                        self.check_value(&init.value, &expected, *span);
                    }
                    init
                }
                hir::ClassInitializationStep::InitBlock { body, .. } => self.constructor_body(body),
            };
            flow = flow.then(next, self.mode);
        }
        flow
    }
}

impl Walk<'_> {
    fn initialize_base(
        &mut self,
        owner: hir::ClassId,
        base: &hir::BaseInitialization,
        span: Span,
    ) -> Flow {
        let hir::BaseInitialization::Super { target, arguments } = base else {
            return Flow::pure();
        };
        match *target {
            hir::BaseInitializerTarget::Local(id) => {
                let class = &self.lower.classes[owner];
                let template = self.lower.class_applications[class.self_application].template;
                let view = class
                    .base_class
                    .and_then(|base| self.lower.declared_parent_value(template, base));
                let explicit = match view {
                    Some(Value::Invariant(fields)) => Some(Value::Group(fields)),
                    view => view,
                };
                self.delegate(Application::Class(id), arguments, explicit.as_ref(), span)
            }
            hir::BaseInitializerTarget::Imported { callable, .. } => {
                let contract = self.lower.dependency_contract(callable, span);
                self.region(&arguments.locals, |walk| {
                    let before = walk.prefix(&arguments.statements, &arguments.args);
                    before.then(walk.construct(&contract, &arguments.args, span), walk.mode)
                })
            }
        }
    }

    pub(super) fn constructor(
        &mut self,
        target: Application,
        args: &[hir::Expr],
        span: Span,
        explicit: Option<&Value>,
    ) -> Flow {
        let (source, types) = self.lower.constructor_effect_source(target);
        let contract = match source {
            Ok(id) => {
                self.edges.insert(Node::Constructor(id));
                let Some(contract) = self.functions.get(&Node::Constructor(id)) else {
                    // A forward edge in the first pass starts with no known normal exit.
                    let (setup, _) = self.arguments(args);
                    return setup.then(Flow::dead(), self.mode);
                };
                contract.clone()
            }
            Err(id) => self.lower.import_constructor_effects(id, span),
        };
        let mut applied = contract.instantiate_types(self.lower, &types);
        let mut shared_payload = false;
        if let (Application::Class(id), [payload]) = (target, applied.params.as_mut_slice()) {
            let app =
                &self.lower.class_applications[self.lower.class_constructor_applications[id].owner];
            if self.lower.is_payload_effect(app.canonical_type) {
                let key = app.canonical_type;
                shared_payload = true;
                self.record_payload_access(key, true);
                self.project_payload(key, payload, None);
                // An explicit type argument can constrain this write further.
                // The handler must also satisfy the shared slot, including the
                // contravariant positions of any nested callback.
                if let Some(arguments) = explicit {
                    let mut requested = payload.clone();
                    self.project_payload(key, &mut requested, Some(arguments));
                    if let Some(required) = payload.meet(&requested) {
                        *payload = required;
                    } else {
                        self.problem(
                            DiagnosticCode::E1132,
                            span,
                            format!(
                                "effect payload contract {} is incompatible with the shared binding contract {}",
                                requested.describe(self.lower), payload.describe(self.lower)
                            ),
                        );
                        return self.arguments(args).0;
                    }
                }
            }
        }
        if types.is_empty() || shared_payload {
            return self.construct(&applied, args, span);
        }

        let parameters = match source {
            Ok(Constructor::Class(id)) => &self.lower.class_constructors[id].parameters,
            Ok(Constructor::Struct(id)) => &self.lower.struct_constructors[id].parameters,
            Err(id) => {
                &self.lower.imported_constructor_templates[id]
                    .signature
                    .parameters
            }
        };
        let params = parameters.iter().map(|p| p.ty).collect::<Vec<_>>();
        let (before, values) = self.arguments(args);
        let first = values.len().saturating_sub(applied.params.len());
        let values = &values[first..];
        let site = generic_values::GenericValues {
            types: &types,
            params: &params,
            values,
            receiver: None,
            explicit,
            span,
        };
        if let Some(arguments) = self.apply_value_parameters(site, &mut applied) {
            // The resulting object's type arguments describe its storage
            // even when they were inferred from constructor arguments.
            applied.result.set_arguments(arguments.invariant());
        }
        before.then(self.invoke(&applied, values, span), self.mode)
    }

    fn construct(&mut self, contract: &Contract, args: &[hir::Expr], span: Span) -> Flow {
        let (before, values) = self.arguments(args);
        // The hidden enclosing instance or capture environment, if any, is
        // evaluated first and is not a source callback parameter.
        let first = values.len().saturating_sub(contract.params.len());
        before.then(self.invoke(contract, &values[first..], span), self.mode)
    }
}
