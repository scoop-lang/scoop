use super::*;

impl Lowerer {
    /// Lexical functions take a hidden closure object before their source
    /// parameters. Only the latter belong to the function value's contract.
    pub(crate) fn resolve_literal_effects<'a>(
        &mut self,
        id: FunctionId,
        types: impl Iterator<Item = Option<&'a ast::TypeRef>>,
        result: Option<&ast::TypeRef>,
        spec: Option<&ast::EffectSpec>,
    ) {
        let mut inferred = Vec::new();
        let mut params = Vec::new();
        for (index, ty) in types.enumerate() {
            let value = if let Some(ty) = ty.filter(|ty| self.has_contract(ty)) {
                self.local_effect_value(ty)
            } else {
                let value = self.erased_value(self.functions[id].params[index + 1].ty);
                if value != Value::Plain {
                    inferred.push(index);
                }
                value
            };
            params.push(value);
        }
        if !inferred.is_empty() {
            self.effect_rows.literal_inputs.insert(id, inferred);
        }
        let result = result
            .filter(|ty| self.has_contract(ty))
            .map(|ty| self.local_effect_value(ty));
        if result.is_none()
            && spec.is_none_or(|spec| spec.span.is_none())
            && params.iter().all(|p| p == &Value::Plain)
        {
            return;
        }
        let row = spec.and_then(|s| s.row.as_deref());
        let open = matches!(row, Some(ast::EffectRow::Set(set)) if set.open.is_some());
        let specified =
            row.map(|row| self.resolve_effect_row(row, &self.local_effect_binder(), true));
        let forbidden = spec
            .and_then(|s| s.forbids.as_deref())
            .map(|s| self.fixed_effect_set(s))
            .unwrap_or_else(Fixed::empty);
        self.effect_rows.declarations.insert(
            id,
            Declaration {
                params,
                result,
                bounds: BTreeMap::new(),
                names: HashMap::new(),
                specified,
                open,
                forbidden,
                span: spec.and_then(|s| s.span).unwrap_or(self.functions[id].span),
            },
        );
    }

    // Calls evaluate inputs into synthetic locals before arranging them in
    // parameter order. Keep the source literal through these moves only.
    pub(crate) fn record_literal_temporary(&mut self, binding: hir::BindingId, value: &hir::Expr) {
        if let Some(view) = self.fixed_argument_view(value).cloned() {
            self.effect_rows.locals.insert(binding, view);
        }
        if !self.effect_rows.literal_inputs.is_empty()
            && let Some(id) = self.contextual_literal(value)
        {
            self.effect_rows.literal_temporaries.insert(binding, id);
        }
    }

    pub(crate) fn record_parameter_views(&mut self, id: FunctionId) {
        let state: &mut State = &mut self.effect_rows;
        if let Some(declaration) = state.declarations.get(&id) {
            for (param, view) in self.functions[id]
                .params
                .iter()
                .rev()
                .zip(declaration.params.iter().rev())
            {
                if !matches!(view, Value::Plain) {
                    state
                        .locals
                        .insert(self.locals[param.local].binding, view.clone());
                }
            }
        }
    }

    fn fixed_argument_view(&self, expr: &hir::Expr) -> Option<&Value> {
        let binding = match &expr.kind {
            hir::ExprKind::Local(id) => self.locals[*id].binding,
            hir::ExprKind::Capture(binding) => *binding,
            _ => return None,
        };
        self.effect_rows.locals.get(&binding)
    }

    fn contextual_literal(&self, expr: &hir::Expr) -> Option<FunctionId> {
        use hir::ExprKind as E;
        let definition = match &expr.kind {
            E::Lambda(id) => self.lambdas[*id].definition,
            E::AnonymousFunction(id) => self.anonymous_functions[*id].definition,
            E::Upcast(source) | E::FunctionCoercion { source, .. } => {
                return self.contextual_literal(source);
            }
            E::Local(local) => {
                return self
                    .effect_rows
                    .literal_temporaries
                    .get(&self.locals[*local].binding)
                    .copied();
            }
            _ => return None,
        };
        match definition {
            hir::LexicalFunctionDefinition::Source { function, .. }
                if self.effect_rows.literal_inputs.contains_key(&function) =>
            {
                Some(function)
            }
            _ => None,
        }
    }

    pub(super) fn apply_literal_context(&mut self, expr: &hir::Expr, formal: &Value) {
        let (Some(id), Value::Function(function)) = (self.contextual_literal(expr), formal) else {
            return;
        };
        let Some(indices) = self.effect_rows.literal_inputs.remove(&id) else {
            return;
        };
        let declaration = self
            .effect_rows
            .declarations
            .get_mut(&id)
            .expect("contextual literal declaration");
        for index in indices {
            if let Some(param) = function.params.get(index) {
                declaration.params[index] = param.clone();
            }
        }
    }

    // The synthetic adapter forwards its arguments to a selected constructor.
    // Its negative positions come from that declaration, even when the caller
    // has not yet solved the surrounding ordinary generic application.
    pub(crate) fn bind_constructor_reference_inputs(
        &mut self,
        adapter: &hir::Expr,
        inputs: constructors::ConstructorInputs,
    ) {
        let Some(id) = self.contextual_literal(adapter) else {
            return;
        };
        let state: &mut State = &mut self.effect_rows;
        if let Some(indices) = state.literal_inputs.get_mut(&id) {
            let decl = state
                .declarations
                .get_mut(&id)
                .expect("contextual literal declaration");
            indices.retain(|&index| {
                let Some(value) = inputs.params.get(index) else {
                    return true;
                };
                if value == &Value::Plain {
                    return true;
                }
                decl.params[index] = value.clone();
                false
            });
            decl.bounds = inputs.bounds;
            if indices.is_empty() {
                state.literal_inputs.remove(&id);
            }
        }
    }

    /// A return can contextualize a higher-order literal just like an
    /// annotated local. Nested literals have their own source context.
    pub(crate) fn resolve_return_literal_inputs(&mut self, expr: &hir::Expr) {
        if self.effect_rows.literal_inputs.is_empty() {
            return;
        }
        let Some(hir::SourceContextSubject::Function(id)) = self
            .current_source_context
            .map(|context| self.source_contexts[context].subject())
        else {
            return;
        };
        if let Some(declaration) = self.effect_rows.declarations.get(id)
            && let Some(result @ Value::Function(_)) = &declaration.result
            && self.contextual_literal(expr).is_some()
        {
            self.apply_literal_context(expr, &result.clone());
        }
    }

    /// Bind only after overload resolution so a rejected candidate cannot
    /// supply a lambda's parameter contracts. TypeId alone erases these rows.
    pub(crate) fn resolve_call_literal_inputs(&mut self, expr: &hir::Expr) {
        if self.effect_rows.literal_inputs.is_empty() {
            return;
        }
        use hir::{ConstructorApplicationRef as Constructor, ExprKind as E};
        let args = match &expr.kind {
            E::Call { args, .. }
            | E::MethodCall { args, .. }
            | E::DirectSuperMethodCall { args, .. }
            | E::ClassInit { args, .. }
            | E::StructInit { args, .. }
            | E::VariantConstruct { args, .. } => args,
            _ => return,
        };
        if !args
            .iter()
            .any(|arg| self.contextual_literal(arg).is_some())
        {
            return;
        }
        let params = match &expr.kind {
            E::Call { callee, .. } => self.callable_literal_params(*callee, expr, args),
            E::MethodCall { callee, .. } | E::DirectSuperMethodCall { callee, .. } => {
                let Some(target) = callee.declared_callable(&self.bound_callable_refs) else {
                    return;
                };
                self.callable_literal_params(target, expr, args)
            }
            E::ClassInit { constructor, .. } => {
                self.constructor_inputs(Constructor::Class(*constructor), expr.span)
                    .params
            }
            E::StructInit { constructor, .. } => {
                self.constructor_inputs(Constructor::Struct(*constructor), expr.span)
                    .params
            }
            E::VariantConstruct { variant, .. } => (0..args.len())
                .map(|i| self.variant_slot(*variant, i).1)
                .collect(),
            _ => unreachable!("only calls and constructions supply literal arguments"),
        };
        // A nominal dispatch receiver, if present, precedes the source inputs.
        for (arg, param) in args.iter().rev().zip(params.iter().rev()) {
            if let Value::Function(contract) = param
                && contract.params.iter().all(|p| p.bound_by(&BTreeMap::new()))
            {
                self.apply_literal_context(arg, param);
            }
        }
    }

    fn callable_literal_params(
        &mut self,
        target: hir::CallableTarget,
        expr: &hir::Expr,
        args: &[hir::Expr],
    ) -> Vec<Value> {
        let span = expr.origin.concrete().evaluation.span;
        let mut params: Vec<Value> = match target {
            hir::CallableTarget::Local(call) => {
                let id = self.callable_function_id(call);
                let Some(d) = self.effect_rows.declarations.get(&id) else {
                    return Vec::new();
                };
                let parameters = d.params.clone();
                let types = self.effect_type_arguments(call);
                parameters
                    .into_iter()
                    .map(|param| param.instantiate_types(self, &types))
                    .collect()
            }
            hir::CallableTarget::Dependency(id) => self.dependency_contract(id, span).params,
            hir::CallableTarget::Application(id) => self.applied_effect_contract(id, span).params,
        };
        // A generic input can also occur under a callback, e.g. (T, (Box<T>) -> Unit).
        // Only fixed views may contextualize a negative position before SCC solving.
        // The normal call check still verifies every argument after substitution.
        let Some((types, _, formal)) = self.generic_value_signature(target) else {
            return params;
        };
        let mut inputs = vec![None; types.len()];
        for (&ty, actual) in formal.iter().rev().zip(args.iter().rev()) {
            if let Some(view) = self.fixed_argument_view(actual) {
                self.collect_generic_values(ty, view, true, &mut inputs);
            }
        }
        let source = expr.origin.definition();
        if let Some(Value::Group(items)) = self
            .effect_rows
            .type_arguments
            .get(&(source.context, source.span))
        {
            for (slot, view) in inputs.iter_mut().rev().zip(items.iter().rev()) {
                if !matches!(view, Value::Plain) {
                    *slot = Some(view.clone());
                }
            }
        }
        let arguments = Value::group(
            inputs
                .into_iter()
                .map(|v| v.unwrap_or(Value::Plain))
                .collect(),
        );
        if !matches!(arguments, Value::Plain) {
            for (&ty, view) in formal.iter().rev().zip(params.iter_mut().rev()) {
                self.apply_value_arguments(ty, view, &arguments);
            }
        }
        params
    }
}
