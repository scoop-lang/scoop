//! Retain the callback positions of each declared parent application.
//! The erased nominal relation is selected by ordinary type checking.
use super::*;

mod overrides;

impl Lowerer {
    pub(crate) fn record_supertype_effects(&mut self, ty: TypeId, source: &ast::TypeRef) {
        let Some(owner) = self.current_owner else {
            return;
        };
        let value = self.effect_value(source, &mut declarations::Binder::default(), false);
        if matches!(value, Value::Plain) {
            return;
        }
        let ty_owner = self.owner_ty(owner);
        if let Some(owner) = self.nominal_application(ty_owner) {
            self.effect_rows
                .supertype_effects
                .insert((owner.template, ty), value.export());
        }
    }

    fn parent_applications(&self, ty: TypeId, id: hir::SourceNominalId) -> Vec<TypeId> {
        match self.types[ty] {
            hir::Type::Class(_) => {
                let def = self.class_definition(id);
                def.base_class
                    .into_iter()
                    .chain(def.interfaces.iter().copied())
                    .collect()
            }
            hir::Type::Interface(_) => self.interface_definition(id).parents.clone(),
            hir::Type::Struct(_) => self.struct_definition(id).interfaces.clone(),
            hir::Type::Enum(_) => self.enum_definition(id).interfaces.clone(),
            _ => unreachable!("a nominal application has a nominal definition"),
        }
    }

    pub(super) fn declared_parent_value(
        &self,
        owner: hir::SourceNominalId,
        parent: TypeId,
    ) -> Option<Value> {
        self.effect_rows
            .supertype_effects
            .get(&(owner, parent))
            .map(Value::import)
    }

    pub(super) fn parameter_owner(
        &self,
        target: hir::CallableTarget,
        parameter: hir::TypeParamId,
    ) -> Option<TypeId> {
        if let Some(&ty) = self.effect_rows.upper_values.owners.get(&parameter) {
            return Some(ty);
        }
        let hir::CallableTarget::Application(app) = target else {
            return None;
        };
        let template = self.imported_generic_applications[app].template;
        let hir::ImportedCallableTypeParameters::Declared(declarations) =
            &self.imported_generic_templates[template].type_parameters
        else {
            return None;
        };
        declarations
            .iter()
            .find(|p| p.id == parameter)?
            .nominal_bounds_in_source_order()
            .into_iter()
            .map(|bound| bound.ty())
            .find(|&ty| !matches!(self.erased_value(ty), Value::Plain))
    }

    pub(super) fn method_effect_owner(&self, target: hir::CallableTarget) -> Option<TypeId> {
        use hir::{Callable, CallableTarget, GenericMethodOwner as G, MethodOwnerApplication as M};
        let owner = match target {
            CallableTarget::Local(Callable::Method(id)) => self.method_applications[id].owner,
            CallableTarget::Local(Callable::GenericMethod(id)) => {
                match self.generic_method_applications[id].owner {
                    G::Class(c) => M::Class(c),
                    G::Struct(s) => M::Struct(s),
                    G::Enum(e) => M::Enum(e),
                    G::Object(o) => M::Object(o),
                }
            }
            CallableTarget::Application(id) => {
                return match self.imported_generic_applications[id].arguments {
                    hir::ImportedCallableArguments::Method { owner, .. } => Some(owner),
                    hir::ImportedCallableArguments::Function(_) => None,
                };
            }
            CallableTarget::Dependency(id) => {
                return self.imported_dependency_callables[id].receiver();
            }
            _ => return None,
        };
        Some(self.method_owner_type(owner))
    }
}

impl Walk<'_> {
    pub(super) fn project_receiver(
        &mut self,
        target: hir::CallableTarget,
        receiver: TypeId,
        value: &mut Value,
        span: Span,
    ) {
        if let Some(owner) = self.lower.method_effect_owner(target) {
            self.project_parent(receiver, owner, value, span);
        }
    }

    pub(super) fn project_parent(
        &mut self,
        from: TypeId,
        to: TypeId,
        value: &mut Value,
        span: Span,
    ) {
        if matches!(value, Value::Instance(..))
            || self
                .lower
                .nominal_application(to)
                .is_some_and(|a| self.lower.effect_rows.instances.has_layout(a.template))
        {
            self.project_instances(from, to, value, span);
        } else {
            self.lower
                .project_nominal_value(from, to, value, span, self.check);
        }
    }
}

impl Lowerer {
    pub(crate) fn check_inherited_callback_slots(&mut self, owner: crate::Owner) {
        if self.effect_rows.supertype_effects.is_empty() {
            return;
        }
        let source = self.owner_ty(owner);
        let Some(application) = self.nominal_application(source) else {
            return;
        };
        if self.parent_applications(source, application.template).len() < 2 {
            return;
        }
        let span = match owner {
            crate::Owner::Class(id) => self.classes[id].span,
            crate::Owner::Interface(id) => self.interfaces[id].span,
            crate::Owner::Struct(id) => self.structs[id].span,
            crate::Owner::Enum(id) => self.enums[id].span,
            crate::Owner::Object(id) => self.objects[id].span,
        };
        self.inherited_callback_view(source, self.erased_value(source), None, Some(span));
    }

    pub(super) fn project_nominal_value(
        &mut self,
        from: TypeId,
        to: TypeId,
        value: &mut Value,
        span: Span,
        check: bool,
    ) {
        if matches!(value, Value::Bottom)
            || self.types_equal(from, to)
            || matches!(self.erased_value(to), Value::Plain)
        {
            return;
        }
        let source = match self.types[from] {
            hir::Type::Param(id) => self
                .effect_rows
                .upper_values
                .owners
                .get(&id)
                .copied()
                .unwrap_or(from),
            _ => from,
        };
        if let Some(parent) =
            self.inherited_callback_view(source, value.clone(), Some(to), check.then_some(span))
        {
            *value = parent;
        }
    }

    // At a declaration, check all paths. During a projection we only
    // need the paths to the selected member's declaring application.
    fn inherited_callback_view(
        &mut self,
        source: TypeId,
        value: Value,
        target: Option<TypeId>,
        check_at: Option<Span>,
    ) -> Option<Value> {
        let mut pending = vec![(source, value)];
        let mut visited = HashMap::<TypeId, Value>::new();
        let mut result = None;
        while let Some((ty, view)) = pending.pop() {
            if let Some(old) = visited.get(&ty) {
                if let Some(span) = check_at
                    && (!old.fits(&view) || !view.fits(old))
                {
                    self.error(
                        DiagnosticCode::E1132,
                        span,
                        format!(
                            "incompatible callback contracts on inherited application `{}`",
                            self.type_name(ty)
                        ),
                    );
                }
                continue;
            }
            visited.insert(ty, view.clone());
            if target.is_some_and(|to| self.types_equal(ty, to)) {
                result = Some(view);
                continue;
            }
            let Some(app) = self.nominal_application(ty) else {
                continue;
            };
            for parent in self.parent_applications(ty, app.template) {
                let parent_ty = self.instantiate_ty(parent, &app.arguments);
                let mut projected = self
                    .declared_parent_value(app.template, parent)
                    .map(|v| v.instantiate_types(self, &app.arguments))
                    .unwrap_or_else(|| self.erased_value(parent));
                self.apply_value_arguments(parent, &mut projected, &view);
                pending.push((parent_ty, projected));
            }
        }
        result
    }
}
