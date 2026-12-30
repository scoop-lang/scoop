use super::*;

mod closures;

#[derive(Clone, Default)]
pub(super) struct Aliases {
    definitions: BTreeMap<hir::ClassId, ast::EffectAliasDecl>,
    resolved: HashMap<hir::SourceNominalId, Fixed>,
    resolving: HashSet<hir::ClassId>,
}

#[derive(Default)]
pub(super) struct Binder {
    pub(super) owner: Option<FunctionId>,
    pub(super) names: HashMap<String, Var>,
    pub(super) bounds: BTreeMap<Var, Fixed>,
}

impl Binder {
    pub(super) fn fresh(&mut self, upper: Fixed) -> Var {
        let variable = Var {
            owner: self.owner,
            index: self.bounds.len() as u32,
        };
        self.bounds.insert(variable, upper);
        variable
    }
}

impl Lowerer {
    pub(crate) fn bind_effect_alias(&mut self, id: hir::ClassId, alias: &ast::EffectAliasDecl) {
        self.effect_rows
            .aliases
            .definitions
            .insert(id, alias.clone());
    }

    pub(crate) fn is_effect_alias_declaration(&self, id: hir::ClassId) -> bool {
        self.effect_rows.aliases.definitions.contains_key(&id)
    }

    pub(crate) fn resolve_effect_aliases(&mut self) {
        let ids = self
            .effect_rows
            .aliases
            .definitions
            .keys()
            .copied()
            .collect::<Vec<_>>();
        for id in ids {
            self.expand_effect_alias(id);
        }
    }

    fn expand_effect_alias(&mut self, id: hir::ClassId) -> Fixed {
        let owner = self.class_applications[self.classes[id].self_application].template;
        if let Some(value) = self.effect_rows.aliases.resolved.get(&owner) {
            return value.clone();
        }
        let alias = self.effect_rows.aliases.definitions[&id].clone();
        let saved = std::mem::replace(&mut self.current_file, self.class_files[&id]);
        if !self.effect_rows.aliases.resolving.insert(id) {
            self.error(
                DiagnosticCode::E1130,
                alias.name.span,
                format!("cyclic effect alias `{}`", alias.name.text),
            );
            self.current_file = saved;
            return Fixed::empty();
        }
        let value = self.fixed_effect_set(&alias.target);
        let mut labels = Vec::new();
        let exported = value.export(|ty| {
            labels.push(*ty);
            *ty
        });
        let access = self.classes[id].access.clone();
        self.check_signature_exposure(
            &hir::DeclarationAccess {
                declared: access.declared,
                lookup: access.lookup,
                slot: None,
            },
            &labels,
            alias.name.span,
            &format!("effect alias `{}`", alias.name.text),
        );
        self.classes[id].definition.effect = Some(hir::EffectDeclaration::Alias(exported));
        self.current_file = saved;
        let aliases = &mut self.effect_rows.aliases;
        aliases.resolving.remove(&id);
        aliases.resolved.insert(owner, value.clone());
        value
    }

    fn effect_alias(&mut self, reference: &ast::QualifiedNameSyntax) -> Fixed {
        use crate::types::ResolvedTypeName;
        let path = reference.segments().cloned().collect::<Vec<_>>();
        let target = match self.resolve_type_name_path(&path, &[]) {
            Ok(Some(ResolvedTypeName::Nominal(owner))) => Some(owner),
            Err(()) => return Fixed::empty(),
            _ => None,
        };
        if let Some(owner) = target {
            if let Some(set) = self.effect_rows.aliases.resolved.get(&owner) {
                return set.clone();
            }
            if let Some(id) = self.source_class_id(owner) {
                if self.is_effect_alias_declaration(id) {
                    return self.expand_effect_alias(id);
                }
            } else if let Some(decl) = self
                .dependencies
                .as_ref()
                .and_then(|d| d.nominal_declaration(owner))
                && let Some(hir::EffectDeclaration::Alias(set)) =
                    decl.interface.declaration_details().effect()
            {
                let set = set.clone();
                let set = match Fixed::try_import(&set, |ty| self.imported_signature_type(ty)) {
                    Ok(set) => set,
                    Err(error) => {
                        self.error(
                            DiagnosticCode::E1130,
                            reference.span,
                            format!("cannot import effect set `{reference}`: {error:?}"),
                        );
                        return Fixed::empty();
                    }
                };
                self.effect_rows.aliases.resolved.insert(owner, set.clone());
                return set;
            }
        }
        self.error(
            DiagnosticCode::E1130,
            reference.span,
            format!("unknown or inaccessible effect set `{reference}`"),
        );
        Fixed::empty()
    }

    fn resolve_effect_item(&mut self, ty: &ast::TypeRef) -> Fixed {
        if let ast::TypeRefKind::Generic(name, args) = &ty.kind
            && name.text == "Throw"
        {
            if let [arg] = args.as_slice() {
                let Some(ty) = self.resolve_type_ref(arg) else {
                    return Fixed::empty();
                };
                if let Some(root) = self.throwable_ty(arg.span)
                    && self.is_subtype(ty, root)
                    && !self.is_nothing_ty(ty)
                {
                    return self.exception_set(ty, false);
                }
            }
            self.error(
                DiagnosticCode::E1130,
                ty.span,
                "Throw requires exactly one Throwable type argument".to_owned(),
            );
            return Fixed::empty();
        }
        self.resolve_effect_atom(ty)
            .map(|key| self.effect_label(key))
            .unwrap_or_else(Fixed::empty)
    }

    pub(super) fn fixed_effect_set(&mut self, set: &ast::EffectSet) -> Fixed {
        if let Some(span) = set.open {
            self.error(
                DiagnosticCode::E1130,
                span,
                "an open tail requires an inferred body".to_owned(),
            );
        }
        set.items.iter().fold(Fixed::empty(), |out, item| {
            let part = match item {
                ast::EffectItem::Atom(ty) => self.resolve_effect_item(ty),
                ast::EffectItem::Spread(name) => self.effect_alias(name),
            };
            out.union(&part)
        })
    }

    fn row_reference(&mut self, reference: &ast::QualifiedNameSyntax, binder: &Binder) -> Row {
        if let Some(var) = reference
            .single_text()
            .and_then(|name| binder.names.get(name))
        {
            return Row::param(*var).intersect(&binder.bounds[var]);
        }
        Row::fixed(self.effect_alias(reference))
    }

    pub(super) fn resolve_effect_row(
        &mut self,
        row: &ast::EffectRow,
        binder: &Binder,
        allow_open: bool,
    ) -> Row {
        match row {
            ast::EffectRow::Set(set) => {
                if !allow_open && let Some(span) = set.open {
                    self.error(
                        DiagnosticCode::E1130,
                        span,
                        "an open tail requires an inferred body".to_owned(),
                    );
                }
                set.items.iter().fold(Row::empty(), |out, item| {
                    let part = match item {
                        ast::EffectItem::Atom(ty) => Row::fixed(self.resolve_effect_item(ty)),
                        ast::EffectItem::Spread(name) => self.row_reference(name, binder),
                    };
                    out.union(&part)
                })
            }
            ast::EffectRow::Ref(name) => self.row_reference(name, binder),
            ast::EffectRow::Union { left, right, .. } => self
                .resolve_effect_row(left, binder, false)
                .union(&self.resolve_effect_row(right, binder, false)),
            ast::EffectRow::Difference { left, right, .. } => self
                .resolve_effect_row(left, binder, false)
                .minus(&self.fixed_effect_set(right)),
        }
    }

    pub(super) fn effect_value(
        &mut self,
        ty: &ast::TypeRef,
        binder: &mut Binder,
        generalize: bool,
    ) -> Value {
        if let Some(view) = self.upper_value(ty) {
            return view.clone();
        }
        if let Some(value) = self.alias_effect_value(ty, binder, generalize) {
            return value;
        }
        let elements = match &ty.kind {
            ast::TypeRefKind::Function(function) => {
                let spec = &function.effects;
                let excluded = spec
                    .forbids
                    .as_deref()
                    .map(|s| self.fixed_effect_set(s))
                    .unwrap_or_else(Fixed::empty);
                let upper = Fixed::all().minus(&excluded);
                let row = if let Some(row) = spec.row.as_deref() {
                    let row = self.resolve_effect_row(row, binder, false);
                    if !row.intersect(&excluded).is_empty() {
                        self.error(
                            DiagnosticCode::E1131,
                            ty.span,
                            "function type permits a forbidden effect".to_owned(),
                        );
                    }
                    row
                } else if generalize {
                    Row::param(binder.fresh(upper.clone())).intersect(&upper)
                } else {
                    Row::fixed(upper)
                };
                let params = function
                    .receiver
                    .as_deref()
                    .into_iter()
                    .chain(function.parameters.iter())
                    .map(|t| self.effect_value(t, binder, false))
                    .collect();
                let result = self.effect_value(&function.return_type, binder, false);
                return Value::Function(Box::new(Contract {
                    receiver_rows: 0,
                    binding_access: Vec::new(),
                    params,
                    result,
                    row,
                    normal: Cond::always(),
                    bounds: BTreeMap::new(),
                }));
            }
            ast::TypeRefKind::Tuple(items)
            | ast::TypeRefKind::Generic(_, items)
            | ast::TypeRefKind::Qualified {
                arguments: items, ..
            }
            | ast::TypeRefKind::AppliedMember {
                arguments: items, ..
            } => items.as_slice(),
            ast::TypeRefKind::Nullable(inner) => std::slice::from_ref(inner.as_ref()),
            _ => return Value::Plain,
        };
        let group = Value::group(
            elements
                .iter()
                .map(|t| self.effect_value(t, binder, false))
                .collect(),
        );
        if matches!(
            ty.kind,
            ast::TypeRefKind::Tuple(_) | ast::TypeRefKind::Nullable(_)
        ) || self
            .effect_rows
            .code_pointers
            .contains(&(self.current_file, ty.span))
        {
            group
        } else {
            group.invariant()
        }
    }

    pub(crate) fn resolve_effect_signature(
        &mut self,
        id: FunctionId,
        signature: &ast::FunctionSignature,
    ) {
        if self.editing_declarations.is_some()
            && (signature.effects.span.is_some()
                || !signature.effect_params.is_empty()
                || !signature.context_parameters.is_empty()
                || signature
                    .params
                    .iter()
                    .any(|param| self.has_contract(&param.ty))
                || signature
                    .return_ty
                    .as_ref()
                    .is_some_and(|ty| self.has_contract(ty))
                || signature
                    .receiver_ty
                    .as_ref()
                    .is_some_and(|ty| self.has_contract(ty)))
            && let Some(editing) = &mut self.editing_declarations
        {
            editing.effect_headers.insert(
                id,
                crate::editing::availability::EffectHeader {
                    span: signature.span,
                    suffix: signature.effects.span,
                },
            );
        }
        let body = matches!(self.functions[id].kind, hir::FunctionKind::User(_));
        let mut binder = Binder {
            owner: Some(id),
            ..Binder::default()
        };
        for name in &signature.effect_params {
            let variable = binder.fresh(Fixed::all());
            if binder.names.insert(name.text.clone(), variable).is_some()
                || signature
                    .type_params
                    .iter()
                    .any(|t| t.name.text == name.text)
            {
                self.error(
                    DiagnosticCode::E1130,
                    name.span,
                    format!("duplicate effect parameter `{}`", name.text),
                );
            }
        }
        for constraint in &signature.effect_constraints {
            if let Some(v) = binder.names.get(&constraint.parameter.text) {
                let excluded = self.resolve_effect_item(&constraint.effect);
                binder.bounds.insert(*v, binder.bounds[v].minus(&excluded));
            } else {
                self.error(
                    DiagnosticCode::E1130,
                    constraint.parameter.span,
                    format!("unknown effect parameter `{}`", constraint.parameter.text),
                );
            }
        }
        self.resolve_upper_values(&mut binder);
        self.resolve_requirement_effects(&binder);
        let params = signature
            .receiver_ty
            .iter()
            .chain(signature.params.iter().map(|p| &p.ty))
            .map(|t| self.effect_value(t, &mut binder, body))
            .collect();
        let result = signature
            .return_ty
            .as_ref()
            .filter(|t| !body || self.has_contract(t))
            .map(|t| self.effect_value(t, &mut binder, false));
        let spec = &signature.effects;
        let open =
            matches!(spec.row.as_deref(),Some(ast::EffectRow::Set(set)) if set.open.is_some());
        let specified = spec
            .row
            .as_deref()
            .map(|r| self.resolve_effect_row(r, &binder, body));
        let forbidden = spec
            .forbids
            .as_deref()
            .map(|s| self.fixed_effect_set(s))
            .unwrap_or_else(Fixed::empty);
        let span = spec
            .row
            .as_deref()
            .map(|row| row.span())
            .or_else(|| spec.forbids.as_deref().map(|s| s.span))
            .unwrap_or(signature.name.span);
        self.effect_rows.declarations.insert(
            id,
            Declaration {
                params,
                result,
                bounds: binder.bounds,
                names: binder.names,
                specified,
                open,
                forbidden,
                span,
            },
        );
    }

    pub(crate) fn resolve_effect_local(
        &mut self,
        binding: hir::BindingId,
        ty: &ast::TypeRef,
        mutable: bool,
        init: &hir::Expr,
    ) {
        if !mutable && !self.has_contract(ty) {
            return;
        }
        let value = self.local_effect_value(ty);
        if value != Value::Plain {
            self.apply_literal_context(init, &value);
            self.effect_rows.locals.insert(binding, value);
        }
    }
    fn local_effect_binder(&self) -> Binder {
        let mut binder = Binder::default();
        if let Some(hir::LexicalDefinitionRoot::Function(id)) = self.definition_root
            && let Some(d) = self.effect_rows.declarations.get(&id)
        {
            binder.names = d.names.clone();
            binder.bounds = d.bounds.clone();
            binder.owner = Some(id);
        }
        binder
    }

    fn local_effect_value(&mut self, ty: &ast::TypeRef) -> Value {
        self.effect_value(ty, &mut self.local_effect_binder(), false)
    }

    pub(crate) fn resolve_call_effect_arguments(
        &mut self,
        args: &[ast::CallTypeArgument],
        result: &hir::Expr,
    ) {
        let origin = result.origin.definition();
        if !args
            .iter()
            .any(|arg| matches!(arg,ast::CallTypeArgument::Explicit(ty) if self.has_contract(ty)))
        {
            // Explicit writable storage fixes even an omitted callback row.
            // In particular, an initial None has no payload from which to
            // infer the contract of callbacks subsequently written here.
            if matches!(args, [ast::CallTypeArgument::Explicit(_)])
                && matches!(result.kind, hir::ExprKind::ArrayGenerate { .. })
                && let Some(array) = self.array_type_info(result.ty)
                && array.kind == crate::types::ArrayKind::Mutable
            {
                let element = self.erased_value(array.element);
                if element != Value::Plain {
                    self.effect_rows
                        .type_arguments
                        .insert((origin.context, origin.span), Value::group(vec![element]));
                }
            }
            return;
        }
        let arguments = Value::group(
            args.iter()
                .map(|arg| match arg {
                    ast::CallTypeArgument::Explicit(ty) => self.local_effect_value(ty),
                    ast::CallTypeArgument::Infer { .. } => Value::Plain,
                })
                .collect(),
        );
        self.effect_rows
            .type_arguments
            .insert((origin.context, origin.span), arguments);
    }

    pub(crate) fn resolve_companion_effect_arguments(
        &mut self,
        qualifier: &ast::Expr,
        result: &hir::Expr,
    ) {
        let ty = match qualifier {
            ast::Expr::TypeQualifier(ty) => ty,
            // An explicit companion name adds a field selector to the
            // qualifier. Only the selected companion takes host binders.
            ast::Expr::FieldAccess(access) => {
                let ast::Expr::TypeQualifier(ty) = access.receiver.as_ref() else {
                    return;
                };
                let (hir::ExprKind::MethodCall { receiver, .. }
                | hir::ExprKind::FieldAccess { receiver, .. }) = &result.kind
                else {
                    return;
                };
                let companion = match self.nominal_target_for_type(receiver.ty) {
                    Some(crate::NominalTarget::Object(object)) => {
                        self.companion_host(object).is_some()
                    }
                    Some(_) => false,
                    None => self
                        .imported_nominal_owner(receiver.ty)
                        .is_some_and(|owner| self.nominal_is_companion(owner)),
                };
                if !companion {
                    return;
                }
                ty
            }
            _ => return,
        };
        if !self.has_contract(ty) {
            return;
        }
        let arguments = self.local_effect_value(ty);
        let origin = result.origin.definition();
        let key = (origin.context, origin.span);
        match result.kind {
            hir::ExprKind::SingletonValue(_) => {
                self.effect_rows.type_arguments.insert(key, arguments);
            }
            hir::ExprKind::MethodCall { .. } | hir::ExprKind::FieldAccess { .. } => {
                // Calls can move the singleton to a hidden temporary before
                // evaluating their arguments. The owner and method have
                // separate type argument lists at the same call site.
                self.effect_rows.companion_arguments.insert(key, arguments);
            }
            _ => {}
        }
    }

    pub(crate) fn record_narrowed_read(&mut self, origin: hir::ExpressionOrigin, ty: TypeId) {
        if !matches!(self.erased_value(ty), Value::Plain) {
            let source = origin.definition();
            self.effect_rows
                .narrowed_reads
                .insert((source.context, source.span, ty));
        }
    }

    pub(crate) fn resolve_effect_view(&mut self, ty: &ast::TypeRef, origin: hir::ExpressionOrigin) {
        if !self.has_contract(ty) {
            return;
        }
        let value = self.local_effect_value(ty);
        let source = origin.definition();
        self.effect_rows
            .views
            .insert((source.context, source.span), value);
    }
}
