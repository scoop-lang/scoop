use super::*;

impl Lowerer {
    pub(crate) fn resolve_context_parameters(
        &mut self,
        declaration: &ast::FunctionSignature,
    ) -> Vec<hir::ContextParameter> {
        let mut parameters: Vec<hir::ContextParameter> = Vec::new();
        let mut names = declaration
            .params
            .iter()
            .map(|parameter| parameter.name.text.clone())
            .collect::<std::collections::HashSet<_>>();
        for parameter in &declaration.context_parameters {
            let Some(ty) = self.resolve_effect_atom(&parameter.ty) else {
                continue;
            };
            if !self.is_payload_effect(ty) {
                self.error(
                    scoop_source::DiagnosticCode::E1115,
                    parameter.ty.span,
                    format!(
                        "using requires a payload effect, found `{}`",
                        self.type_name(ty)
                    ),
                );
                continue;
            }
            if parameters
                .iter()
                .any(|earlier| self.types_equal(earlier.ty, ty))
            {
                self.error(
                    scoop_source::DiagnosticCode::E1116,
                    parameter.ty.span,
                    format!("duplicate effect key `{}`", self.type_name(ty)),
                );
            }
            let label = match &parameter.label {
                ast::ContextParameterLabel::Named(name) => {
                    if !names.insert(name.text.clone()) {
                        self.error(
                            scoop_source::DiagnosticCode::E0301,
                            name.span,
                            format!("duplicate using or value parameter `{}`", name.text),
                        );
                    }
                    hir::ContextParameterLabel::Named(name.text.clone())
                }
                ast::ContextParameterLabel::Unnamed(_) => hir::ContextParameterLabel::Unnamed,
            };
            parameters.push(hir::ContextParameter {
                label,
                ty,
                span: parameter.span,
            });
        }
        if !parameters.is_empty() {
            for annotation in &declaration.annotations {
                if matches!(
                    annotation.name.single_text(),
                    Some("Extern" | "Intrinsic" | "NoGC")
                ) {
                    self.error(
                        scoop_source::DiagnosticCode::E1118,
                        annotation.span,
                        format!(
                            "using declarations cannot be annotated with `@{}`",
                            annotation.name
                        ),
                    );
                }
            }
        }
        parameters
    }

    pub(crate) fn lower_context_entry(
        &mut self,
        function: hir::FunctionId,
        implicit_parameter_span: Option<ast::Span>,
    ) -> Vec<hir::Statement> {
        let mut parameters = self.functions[function].context_parameters.clone();
        if let Some(span) = implicit_parameter_span {
            for parameter in &mut parameters {
                parameter.span = span;
            }
        }
        if !parameters.is_empty() {
            if let Err(error) = self.prepare_missing_context_exception_type() {
                self.error(
                    scoop_source::DiagnosticCode::E1403,
                    parameters[0].span,
                    format!("cannot materialize context exception: {error:?}"),
                );
            }
            self.option_type(self.string);
        }
        parameters
            .into_iter()
            .enumerate()
            .filter_map(|(index, parameter)| {
                let lookup = hir::Expr {
                    kind: hir::ExprKind::ContextLookup(hir::ContextRequirementRef {
                        declaration: hir::ContextRequirementOwner::Source(function),
                        diagnostic: hir::ContextDiagnostic {
                            declaration: self.functions[function].name.clone(),
                            label: parameter.label.clone(),
                        },
                        parameter: hir::ContextParameterIndex(
                            index.try_into().expect("context parameter index fits u32"),
                        ),
                    }),
                    ty: parameter.ty,
                    span: parameter.span,
                    origin: self.expression_origin(parameter.span),
                };
                let kind = match parameter.label {
                    hir::ContextParameterLabel::Named(name) => {
                        let lookup = self.project_effect_payload(lookup)?;
                        let local = self.alloc_declared_local(
                            name.clone(),
                            lookup.ty,
                            false,
                            parameter.span,
                        );
                        self.scopes.declare(name, local);
                        hir::StatementKind::ValDecl {
                            pattern: hir::Pattern::Binding { local },
                            init: lookup,
                        }
                    }
                    hir::ContextParameterLabel::Unnamed => hir::StatementKind::Expr(lookup),
                };
                Some(hir::Statement {
                    kind,
                    span: parameter.span,
                })
            })
            .collect()
    }
}

impl Lowerer {
    pub(crate) fn resolve_effect_atom(&mut self, reference: &ast::TypeRef) -> Option<TypeId> {
        let key = self.resolve_type_or_effect(reference)?;
        if let Some(effect) = self.effect_kind(key) {
            if matches!(effect, hir::EffectDeclaration::Alias(_)) {
                self.error(
                    scoop_source::DiagnosticCode::E1130,
                    reference.span,
                    format!(
                        "effect set `{}` must be expanded with `..` inside a set",
                        self.type_name(key)
                    ),
                );
                return None;
            }
            return Some(key);
        }
        self.error(
            scoop_source::DiagnosticCode::E1115,
            reference.span,
            format!(
                "expected an effect application, found type `{}`",
                self.type_name(key)
            ),
        );
        None
    }

    fn effect_declaration(&self, owner: hir::SourceNominalId) -> Option<hir::EffectDeclaration> {
        match self.nominal_owners.get(&owner) {
            Some(crate::Owner::Class(id)) => self.classes[*id]
                .effect
                .as_ref()
                .map(hir::EffectDeclaration::kind),
            Some(_) => None,
            None => self
                .dependencies
                .as_ref()?
                .nominal_declaration(owner)?
                .interface
                .declaration_details()
                .effect()
                .map(hir::EffectDeclaration::kind),
        }
    }

    fn effect_kind(&self, key: TypeId) -> Option<hir::EffectDeclaration> {
        let Type::Class(application) = self.types[key] else {
            return None;
        };
        self.effect_declaration(self.class_applications[application].template)
    }

    fn effect_at_path(
        &mut self,
        path: &[ast::Ident],
        arguments: &[ast::TypeRef],
    ) -> Result<Option<(hir::SourceNominalId, hir::EffectDeclaration)>, ()> {
        // Like ordinary type resolution, consider parameters before looking
        // up declarations. A handler can omit arguments for payload inference.
        if let [name] = path
            && (self
                .type_params_in_scope
                .iter()
                .any(|parameter| parameter.name == name.text)
                || self.outer_type_parameter_owner(&name.text).is_some())
        {
            return Ok(None);
        }
        let Some(crate::types::ResolvedTypeName::Nominal(owner)) =
            self.resolve_type_name_path(path, arguments)?
        else {
            return Ok(None);
        };
        Ok(self.effect_declaration(owner).map(|effect| (owner, effect)))
    }

    pub(crate) fn is_effect_type(&self, key: TypeId) -> bool {
        self.effect_kind(key).is_some()
    }

    pub(crate) fn is_payload_effect(&self, key: TypeId) -> bool {
        matches!(
            self.effect_kind(key),
            Some(hir::EffectDeclaration::Payload { .. })
        )
    }

    pub(crate) fn is_required_effect(&self, key: TypeId) -> bool {
        self.effect_kind(key)
            .is_some_and(|effect| effect.is_required())
    }

    fn project_effect_payload(&mut self, receiver: hir::Expr) -> Option<hir::Expr> {
        let Type::Class(application) = self.types[receiver.ty] else {
            unreachable!("a payload effect has a nominal binding key")
        };
        let app = self.class_applications[application].clone();
        let Some(value) = self
            .class_definition(app.template)
            .fields
            .first()
            .map(|field| field.ty)
        else {
            self.error(
                scoop_source::DiagnosticCode::E1115,
                receiver.span,
                "the effect declaration has no valid payload".into(),
            );
            return None;
        };
        let ty = self.instantiate_ty(value, &app.arguments);
        let field = if let Some(class) = self.source_class_id(app.template) {
            self.class_field_reference(application, self.classes[class].fields[0])
        } else {
            hir::FieldRef::ClassField {
                owner: receiver.ty,
                field: self.loaded_class_definitions[&app.template].field_identity(0),
            }
        };
        Some(hir::Expr {
            span: receiver.span,
            origin: receiver.origin,
            kind: ExprKind::FieldAccess {
                receiver: Box::new(receiver),
                field,
            },
            ty,
        })
    }

    pub(super) fn lower_effect_query(
        &mut self,
        call: &ast::CallExpr,
        sink: &mut Vec<hir::Statement>,
        expected: Option<TypeId>,
    ) -> Option<hir::Expr> {
        let [ast::CallTypeArgument::Explicit(reference)] = &call.type_args[..] else {
            return self.lower_call(call, sink, expected);
        };
        // Only a bound effect selects the special unqualified query syntax.
        let mut probe = self.probe_state();
        let path = match &reference.kind {
            ast::TypeRefKind::Named(name) | ast::TypeRefKind::Generic(name, _) => {
                std::slice::from_ref(name)
            }
            ast::TypeRefKind::Qualified { path, .. } => path,
            _ => return self.lower_call(call, sink, expected),
        };
        if !matches!(probe.effect_at_path(path, &[]), Ok(Some(_))) {
            return self.lower_call(call, sink, expected);
        }
        let key = self.resolve_effect_atom(reference)?;
        if !self.is_payload_effect(key) {
            self.error(
                scoop_source::DiagnosticCode::E1115,
                reference.span,
                format!(
                    "{} requires a payload effect, found marker `{}`",
                    call.callee.text,
                    self.type_name(key)
                ),
            );
            return None;
        }
        let required = call.callee.text == "ask";
        if required {
            if let Err(error) = self.prepare_missing_context_exception_type() {
                self.error(
                    scoop_source::DiagnosticCode::E1403,
                    call.span,
                    format!("cannot materialize binding exception: {error:?}"),
                );
                return None;
            }
            self.option_type(self.string);
        }
        let lookup = hir::Expr {
            kind: ExprKind::ContextQuery { required },
            ty: if required { key } else { self.option_type(key) },
            span: call.span,
            origin: self.expression_origin(call.span),
        };
        if required {
            self.project_effect_payload(lookup)
        } else {
            self.project_optional_value(lookup, call.span, sink, |state, receiver, _| {
                state.project_effect_payload(receiver)
            })
        }
    }
}

mod handler;
