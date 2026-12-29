//! A handler's payloads are materialized in the outer environment. Nested
//! context scopes below the static boundary provide LIFO restoration on every
//! exit, including failures during a subsequent push.
use super::*;

impl Lowerer {
    pub(in crate::expr) fn lower_effect_scope(
        &mut self,
        items: &[ast::HandlerItem],
        source_body: &ast::Block,
        span: Span,
        sink: &mut Vec<hir::Statement>,
        expected: Option<TypeId>,
    ) -> Option<hir::Expr> {
        let mut keys = Vec::with_capacity(items.len());
        let mut values = Vec::new();
        for item in items {
            let (path, arguments): (&[ast::Ident], &[ast::TypeRef]) = match &item.effect.kind {
                ast::TypeRefKind::Named(name) => (std::slice::from_ref(name), &[]),
                ast::TypeRefKind::Generic(name, arguments) => {
                    (std::slice::from_ref(name), arguments)
                }
                ast::TypeRefKind::Qualified { path, arguments } => (path, arguments),
                _ => {
                    self.error(
                        scoop_source::DiagnosticCode::E1115,
                        item.effect.span,
                        "a handle item must name an effect".into(),
                    );
                    return None;
                }
            };
            let name = path.last().expect("an effect name is nonempty");
            if name.text == "Throw" {
                self.error(
                    scoop_source::DiagnosticCode::E1115,
                    item.effect.span,
                    "Throw cannot appear in handle; use try/catch".into(),
                );
                return None;
            }
            let Some((owner, effect)) = self.effect_at_path(path, arguments).ok()? else {
                self.error(
                    scoop_source::DiagnosticCode::E1115,
                    item.effect.span,
                    format!("expected an effect declaration for `{}`", name.text),
                );
                return None;
            };
            if matches!(effect, hir::EffectDeclaration::Alias(_)) {
                self.error(
                    scoop_source::DiagnosticCode::E1115,
                    item.effect.span,
                    "a handle item requires a single effect, found an effect set".into(),
                );
                return None;
            }
            let local = self.source_class_id(owner);
            let allowed = match effect.handler() {
                Some(hir::DeclaredVisibilityV1::Public) => true,
                Some(hir::DeclaredVisibilityV1::Internal) => local.is_some(),
                Some(hir::DeclaredVisibilityV1::Private) => {
                    local.is_some_and(|id| self.class_files[&id] == self.current_file)
                }
                Some(hir::DeclaredVisibilityV1::Protected) | None => false,
            };
            if !allowed {
                self.error(
                    scoop_source::DiagnosticCode::E0403,
                    item.effect.span,
                    format!("effect `{}` cannot be handled here", name.text),
                );
                return None;
            }
            let key = match (effect, &item.value) {
                (hir::EffectDeclaration::Alias(_), _) => {
                    unreachable!("aliases were rejected above")
                }
                (hir::EffectDeclaration::Marker { .. }, None) => {
                    self.resolve_effect_atom(&item.effect)?
                }
                (hir::EffectDeclaration::Marker { .. }, Some(_)) => {
                    self.error(
                        scoop_source::DiagnosticCode::E1115,
                        item.span,
                        format!("marker `{}` takes no payload", name.text),
                    );
                    return None;
                }
                (hir::EffectDeclaration::Payload { .. }, None) => {
                    self.error(
                        scoop_source::DiagnosticCode::E1115,
                        item.span,
                        format!("effect `{}` requires a payload", name.text),
                    );
                    return None;
                }
                (hir::EffectDeclaration::Payload { .. }, Some(value)) => {
                    let call = ast::CallExpr {
                        callee: name.clone(),
                        type_args: arguments
                            .iter()
                            .cloned()
                            .map(ast::CallTypeArgument::Explicit)
                            .collect(),
                        args: vec![ast::CallArgument::positional(value.clone())],
                        span: item.span,
                    };
                    let boxed = if let Some(class) = local {
                        self.lower_class_construct(
                            class,
                            CallSite {
                                type_args: &call.type_args,
                                args: &call.args,
                                span: call.span,
                            },
                            sink,
                            None,
                        )?
                    } else {
                        self.lower_imported_effect_box(owner, &call, sink)?
                    };
                    self.resolve_call_effect_arguments(&call.type_args, boxed.origin);
                    let key = boxed.ty;
                    values.push(self.materialize_temporary(
                        "$binding".into(),
                        boxed,
                        item.span,
                        sink,
                    ));
                    key
                }
            };
            if keys.iter().any(|previous| self.types_equal(*previous, key)) {
                self.error(
                    scoop_source::DiagnosticCode::E1116,
                    item.effect.span,
                    format!("duplicate effect key `{}`", self.type_name(key)),
                );
                return None;
            }
            keys.push(key);
        }
        let mut body = self.lower_value_block(source_body, expected)?;
        let result = self.finish_control_value("handle", span, expected, &mut [&mut body])?;
        let mut statements = body.statements;
        for value in values.into_iter().rev() {
            statements = vec![hir::Statement {
                span: value.span,
                kind: hir::StatementKind::ContextScope {
                    value,
                    body: statements,
                },
            }];
        }
        sink.push(hir::Statement {
            span,
            kind: hir::StatementKind::EffectScope {
                keys,
                body: statements,
            },
        });
        Some(result)
    }

    fn lower_imported_effect_box(
        &mut self,
        owner: hir::SourceNominalId,
        call: &ast::CallExpr,
        sink: &mut Vec<hir::Statement>,
    ) -> Option<hir::Expr> {
        let candidates = self.dependencies.as_ref()?.constructor_candidates(owner);
        let Ok(mut candidates) = candidates else {
            self.error(
                scoop_source::DiagnosticCode::E1115,
                call.span,
                "the imported effect payload is unavailable".into(),
            );
            return None;
        };
        let Some(candidate) = candidates.pop() else {
            self.error(
                scoop_source::DiagnosticCode::E1115,
                call.span,
                "the imported effect has no payload constructor".into(),
            );
            return None;
        };
        match self.probe_imported_constructor(candidate, call, None, None) {
            Ok(probe) => self.commit_imported_dependency_callable(probe, sink),
            Err(failure) => {
                self.commit_layer_diagnostics(&failure);
                None
            }
        }
    }
}
