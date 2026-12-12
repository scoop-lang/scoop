use super::*;
use crate::FnVarargOmission;
use scoop_source::DiagnosticCode as C;

impl Lowerer {
    pub(crate) fn resolve_default_argument(
        &mut self,
        source: DefaultArgumentSource,
        span: ast::Span,
    ) -> Prepared {
        match source {
            DefaultArgumentSource::Ready(template) => Ok(template),
            DefaultArgumentSource::InvalidSignature => {
                self.default_preparation.mark_dependency_unavailable();
                Err(DefaultFailure::Unavailable)
            }
            DefaultArgumentSource::Parameter(key) => self.request_default(
                key,
                Request::Omitted {
                    file: self.current_text_file(),
                    span,
                },
            ),
        }
    }

    pub(in crate::defaults) fn resolve_inherited_template(
        &mut self,
        key: SourceDefaultKey,
    ) -> Prepared {
        self.request_default(key, Request::Inherited)
    }

    pub(super) fn check_default(&mut self, key: SourceDefaultKey) {
        let _ = self.request_default(key, Request::Declaration);
    }

    // A failed probe may commit diagnostics without committing its template arena.
    // Reuse the definition diagnostics in the receiving scope, even for cached failures.
    fn request_default(&mut self, key: SourceDefaultKey, request: Request) -> Prepared {
        let result = self.prepare_default(key, request);
        if matches!(result, Err(DefaultFailure::Unavailable)) {
            self.default_preparation.mark_dependency_unavailable();
        }
        if let Err(DefaultFailure::Diagnosed(errors)) = &result {
            for error in errors.iter() {
                if !self.diagnostics.contains(error) {
                    self.diagnostics.push(error.clone());
                }
            }
        }
        result
    }

    fn prepare_default(&mut self, key: SourceDefaultKey, request: Request) -> Prepared {
        match self.default_preparation.states.get(&key) {
            Some(PreparationState::Ready(template)) => return Ok(*template),
            Some(PreparationState::Failed(errors)) => {
                return Err(DefaultFailure::Diagnosed(errors.clone()));
            }
            Some(PreparationState::Active(start)) => {
                return Err(self.default_cycle(
                    *start,
                    Frame {
                        key,
                        request,
                        unavailable: false,
                    },
                ));
            }
            None => {}
        }
        let Some(recipe) = self.default_preparation.recipes.get(&key.owner).cloned() else {
            if self
                .default_preparation
                .invalid_signatures
                .contains(&key.owner)
            {
                return Err(DefaultFailure::Unavailable);
            }
            return Err(DefaultFailure::single(ast::Diagnostic::internal(
                C::ICE0501,
                "unregistered source default in a complete signature",
            )));
        };
        let Some(parameter) = recipe.sources.get(key.position as usize) else {
            return Err(DefaultFailure::single(ast::Diagnostic::internal(
                C::ICE0501,
                "source default parameter index exceeds the registered signature",
            )));
        };

        let preparation = &mut *self.default_preparation;
        preparation
            .states
            .insert(key, PreparationState::Active(preparation.active.len()));
        preparation.active.push(Frame {
            key,
            request,
            unavailable: false,
        });
        let file = std::mem::replace(&mut self.current_file, recipe.file);
        let paths = std::mem::replace(&mut self.definition_paths, recipe.paths.clone());
        // Collect only diagnostics from this definition (including its selected dependencies).
        let outer = std::mem::take(&mut self.diagnostics);
        let expression = match &parameter.calling {
            FnParamCalling::Default { expression }
            | FnParamCalling::Vararg {
                omission: FnVarargOmission::Default { expression },
                ..
            } => Some(expression),
            FnParamCalling::Required
            | FnParamCalling::Vararg {
                omission: FnVarargOmission::EmptyArray,
                ..
            } => None,
        };
        let template = if let Some(expression) = expression {
            self.observe_default_preparation(key, &recipe, |lowerer| match &recipe.kind {
                RecipeKind::Export(owner) => {
                    let captures = std::mem::take(&mut lowerer.capture_contexts);
                    let result = lowerer
                        .lower_export_default(
                            *owner,
                            expression,
                            parameter,
                            key.position as usize,
                            &recipe.sources,
                            &recipe.context,
                        )
                        .map(DefaultExprTemplateRef::Export);
                    lowerer.capture_contexts = captures;
                    result
                }
                RecipeKind::Local(environment) => lowerer
                    .lower_local_default(
                        expression,
                        parameter,
                        key.position as usize,
                        &recipe.sources,
                        &recipe.context,
                        environment,
                    )
                    .map(DefaultExprTemplateRef::Local),
            })
        } else {
            self.prepare_inherited_default(key, parameter.name.span)
        };
        self.current_file = file;
        self.definition_paths = paths;
        let diagnostics = std::mem::replace(&mut self.diagnostics, outer);
        let unavailable = self.default_preparation.dependency_unavailable();
        self.default_preparation.active.pop();
        self.default_preparation.states.remove(&key);
        if self.body_cancelled() {
            return Err(DefaultFailure::Cancelled);
        }
        let (errors, warnings) = diagnostics
            .into_iter()
            .partition::<Vec<_>, _>(|diagnostic| {
                diagnostic.severity == ast::DiagnosticSeverity::Error
            });
        self.diagnostics.extend(warnings);
        if let Some(errors) = hir::NonEmptyVec::from_vec(errors) {
            let errors = Rc::new(errors);
            self.default_preparation
                .states
                .insert(key, PreparationState::Failed(errors.clone()));
            Err(DefaultFailure::Diagnosed(errors))
        } else if let Some(template) = template {
            self.default_preparation
                .states
                .insert(key, PreparationState::Ready(template));
            Ok(template)
        } else if unavailable || self.editing_prepared_bodies.is_some() {
            Err(DefaultFailure::Unavailable)
        } else {
            Err(DefaultFailure::single(ast::Diagnostic::at_file(
                C::ICE0501,
                recipe.file,
                parameter.name.span,
                "default lowering produced neither a template nor a failure",
            )))
        }
    }

    fn default_cycle(&self, start: usize, closing: Frame) -> DefaultFailure {
        let prep = &self.default_preparation;
        // Exclude the edge entering the cycle. Inheritance contributes no source call.
        let edge = prep.active[start + 1..]
            .iter()
            .chain(std::iter::once(&closing))
            .filter_map(|frame| match frame.request {
                Request::Omitted { file, span } => Some((frame.key, file, span)),
                _ => None,
            })
            .min_by_key(|(key, _, _)| (prep.recipes[&key.owner].order, key.position));
        let Some((key, file, span)) = edge else {
            return DefaultFailure::single(ast::Diagnostic::internal(
                C::ICE0501,
                "inherited default cycle contains no omitted argument",
            ));
        };
        let recipe = &prep.recipes[&key.owner];
        let parameter = &recipe.sources[key.position as usize];
        DefaultFailure::single(ast::Diagnostic::at_file(
            C::E0722,
            file,
            span,
            format!(
                "cyclic default expansion for parameter `{}` in `{}`",
                parameter.name.text, recipe.context.callable_name
            ),
        ))
    }
}

impl DefaultFailure {
    fn single(diagnostic: ast::Diagnostic) -> Self {
        Self::Diagnosed(Rc::new(hir::NonEmptyVec::new(diagnostic, Vec::new())))
    }
}
