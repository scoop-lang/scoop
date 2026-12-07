use super::*;

impl Lowerer {
    /// `name = value`: the target must be a declared, mutable local and
    /// the value type must match the local's type. Inside a class
    /// or interface method a bare name may also denote a member property
    /// (`y = v` meaning `this.y = v`): `var` properties store through
    /// `this`, `val` properties are immutable (diagnostic).
    /// Value-type fields stay unwritable as before.
    pub(super) fn lower_local_assign(
        &mut self,
        assign: &ast::Assign,
        name: &ast::Ident,
        out: &mut Vec<hir::Statement>,
    ) -> Option<hir::StatementKind> {
        if name.text == "field" && self.backing_field_context.is_some() {
            let (read, write) = self.contextual_backing_field(name.span)?;
            let Some(target) = write else {
                self.error(
                    scoop_source::DiagnosticCode::E1501,
                    name.span,
                    "cannot assign to an immutable backing field".to_string(),
                );
                return None;
            };
            let mut sink = Vec::new();
            let value = self.lower_expr(&assign.value, &mut sink, Some(read.ty))?;
            if !self.is_subtype(value.ty, read.ty) {
                self.error(
                    scoop_source::DiagnosticCode::E0501,
                    assign.value.span(),
                    format!(
                        "cannot assign value of type {} to backing field of type {}",
                        self.type_name(value.ty),
                        self.type_name(read.ty)
                    ),
                );
                return None;
            }
            let value = self.adapt_to(value, read.ty);
            out.extend(sink);
            return Some(hir::StatementKind::Assign { target, value });
        }
        if self.scopes.is_rejected(&name.text) {
            return None;
        }
        let Some(local) = self.scopes.lookup(&name.text) else {
            if self.constructor_params_in_scope.contains_key(&name.text) {
                self.error(
                    scoop_source::DiagnosticCode::E1501,
                    name.span,
                    format!(
                        "cannot assign to immutable constructor parameter `{}`",
                        name.text
                    ),
                );
                return None;
            }
            if self.initialization_context.is_some()
                && self.initializing_receiver_has_field(&name.text)
            {
                return self.lower_initializing_field_assign(assign, name, out);
            }
            if let Some(capture) = self.available_capture(&name.text) {
                if let Some(plan) = self.local_delegate_plans.get(&capture.binding).cloned() {
                    if !plan.mutable {
                        self.error(
                            scoop_source::DiagnosticCode::E1501,
                            name.span,
                            format!("cannot assign to immutable property `{}`", name.text),
                        );
                        return None;
                    }
                    let storage = self.lower_capture(name)?;
                    return self.lower_local_delegate_assign(
                        assign,
                        name,
                        storage,
                        capture.binding,
                        plan.property_ty,
                        out,
                    );
                }
                if capture.mutable {
                    self.error_with_note(scoop_source::DiagnosticCode::E1502,
                        name.span,
                        format!("cannot capture mutable local `{__diagnostic_arg0}`" , __diagnostic_arg0 = name.text), scoop_source::DiagnosticNote::without_location(scoop_source::DiagnosticCode::H1501, "bind its current value to a `val` snapshot or capture explicit reference state".to_owned()));
                } else {
                    self.error(
                        scoop_source::DiagnosticCode::E1501,
                        name.span,
                        format!("cannot assign to immutable variable `{}`", name.text),
                    );
                }
                return None;
            }
            for binding in self.implicit_receivers() {
                let receiver_ty = binding.ty;
                match self.types[receiver_ty].clone() {
                    Type::Class(_) | Type::Interface(_) => {
                        if self
                            .find_accessible_nominal_property(receiver_ty, &name.text)
                            .is_some()
                        {
                            let receiver =
                                self.lower_implicit_receiver_binding(binding, name.span)?;
                            let mut sink = Vec::new();
                            let kind =
                                self.assign_class_field(assign, receiver, name, &mut sink)?;
                            out.extend(sink);
                            return Some(kind);
                        }
                        if let Some(property) = self
                            .resolve_imported_member_property(receiver_ty, name)
                            .ok()?
                        {
                            let receiver =
                                self.lower_implicit_receiver_binding(binding, name.span)?;
                            let mut sink = Vec::new();
                            let kind = self.assign_imported_member_property(
                                assign, property, receiver, name, &mut sink,
                            )?;
                            out.extend(sink);
                            return Some(kind);
                        }
                    }
                    Type::Struct(_) | Type::Enum(_)
                        if self
                            .find_accessible_nominal_property(receiver_ty, &name.text)
                            .is_some() =>
                    {
                        self.error(
                            scoop_source::DiagnosticCode::E1501,
                            name.span,
                            format!("cannot assign to immutable property `{}`", name.text),
                        );
                        return None;
                    }
                    _ => {}
                }
            }
            let mut selected_value = None;
            if !self.implicit_receivers().is_empty() {
                let mut sink = Vec::new();
                match self.resolve_implicit_value_write(name, &mut sink) {
                    crate::properties::ImplicitValueResolution::ExtensionProperty(property) => {
                        let expected = property.value_type();
                        let value = self.lower_expr(&assign.value, &mut sink, Some(expected))?;
                        if !self.is_subtype(value.ty, expected) {
                            self.error_with_invariance(
                                scoop_source::DiagnosticCode::E0501,
                                assign.value.span(),
                                format!(
                                    "cannot assign value of type {} to property `{}` of type {}",
                                    self.type_name(value.ty),
                                    name.text,
                                    self.type_name(expected)
                                ),
                                value.ty,
                                expected,
                            );
                            return None;
                        }
                        let value = self.adapt_to(value, expected);
                        out.extend(sink);
                        return self.lower_extension_property_write(*property, value, name.span);
                    }
                    crate::properties::ImplicitValueResolution::Value { target, .. } => {
                        selected_value = Some(target);
                    }
                    crate::properties::ImplicitValueResolution::NoApplicable(failure) => {
                        self.commit_layer_diagnostics(&failure);
                        return None;
                    }
                    crate::properties::ImplicitValueResolution::Failed => return None,
                    crate::properties::ImplicitValueResolution::NoCandidate => {}
                }
            }
            let target = match selected_value {
                Some(value) => Some(value),
                None => self.resolve_value_name(name).ok()?,
            };
            if let Some(target) = target {
                return self.assign_resolved_value(target, name, assign, out);
            }
            self.error(
                scoop_source::DiagnosticCode::E0401,
                name.span,
                format!("unknown variable `{}`", name.text),
            );
            return None;
        };
        let binding = self.locals[local].binding;
        self.observe_local_use(binding, name.span, hir::EditingLocalRole::Write);
        if let Some(plan) = self.local_delegate_plans.get(&binding).cloned() {
            if !plan.mutable {
                self.error(
                    scoop_source::DiagnosticCode::E1501,
                    name.span,
                    format!("cannot assign to immutable property `{}`", name.text),
                );
                return None;
            }
            let storage = hir::Expr {
                kind: hir::ExprKind::Local(local),
                ty: self.locals[local].ty,
                span: name.span,
                origin: self.expression_origin(name.span),
            };
            return self.lower_local_delegate_assign(
                assign,
                name,
                storage,
                binding,
                plan.property_ty,
                out,
            );
        }
        if !self.locals[local].mutable {
            self.error(
                scoop_source::DiagnosticCode::E1501,
                name.span,
                format!("cannot assign to immutable variable `{}`", name.text),
            );
            return None;
        }
        let expected = self.locals[local].ty;
        let mut sink = Vec::new();
        let value = self.lower_expr(&assign.value, &mut sink, Some(expected))?;
        if !self.is_subtype(value.ty, expected) {
            let expected_name = self.type_name(expected);
            let found = self.type_name(value.ty);
            self.error_with_invariance(
                scoop_source::DiagnosticCode::E0501,
                assign.value.span(),
                format!(
                    "cannot assign value of type {found} to `{}` of type {expected_name}",
                    name.text
                ),
                value.ty,
                expected,
            );
            return None;
        }
        let value = self.adapt_to(value, expected);
        out.extend(sink);
        Some(hir::StatementKind::Assign {
            target: hir::AssignTarget::Local(local),
            value,
        })
    }

    pub(super) fn assign_resolved_value(
        &mut self,
        target: crate::imports::lookup::values::ResolvedValueTarget,
        name: &ast::Ident,
        assign: &ast::Assign,
        out: &mut Vec<hir::Statement>,
    ) -> Option<hir::StatementKind> {
        use crate::imports::lookup::values::{ResolvedValueTarget, ValueTarget};
        let property = match target {
            ResolvedValueTarget::Dependency(binding)
                if matches!(binding.target(), hir::ImportedTarget::Property(_)) =>
            {
                return self.lower_imported_dependency_property_assignment(
                    &binding,
                    name,
                    &assign.value,
                    out,
                );
            }
            ResolvedValueTarget::Materialized(ValueTarget::Property(property)) => property,
            _ => {
                self.error(
                    scoop_source::DiagnosticCode::E1501,
                    name.span,
                    format!("cannot assign to immutable value `{}`", name.text),
                );
                return None;
            }
        };
        let (owner, receiver) = self.named_property_receiver(property, name.span)?.parts();
        let expected = self.infer_property_type(property)?;
        let mut sink = Vec::new();
        let receiver = receiver.map(|receiver| {
            self.materialize_place_expr(receiver, "property_receiver", name.span, &mut sink)
        });
        let value = self.lower_expr(&assign.value, &mut sink, Some(expected))?;
        if !self.is_subtype(value.ty, expected) {
            self.error_with_invariance(
                scoop_source::DiagnosticCode::E0501,
                assign.value.span(),
                format!(
                    "cannot assign value of type {} to property `{}` of type {}",
                    self.type_name(value.ty),
                    name.text,
                    self.type_name(expected)
                ),
                value.ty,
                expected,
            );
            return None;
        }
        let value = self.adapt_to(value, expected);
        let write = self.lower_property_write(property, owner, receiver, value, name.span)?;
        out.extend(sink);
        Some(write)
    }

    fn lower_local_delegate_assign(
        &mut self,
        assign: &ast::Assign,
        name: &ast::Ident,
        storage: hir::Expr,
        binding: hir::BindingId,
        expected: TypeId,
        out: &mut Vec<hir::Statement>,
    ) -> Option<hir::StatementKind> {
        let mut sink = Vec::new();
        let value = self.lower_expr(&assign.value, &mut sink, Some(expected))?;
        if !self.is_subtype(value.ty, expected) {
            self.error_with_invariance(
                scoop_source::DiagnosticCode::E0501,
                assign.value.span(),
                format!(
                    "cannot assign value of type {} to property `{}` of type {}",
                    self.type_name(value.ty),
                    name.text,
                    self.type_name(expected)
                ),
                value.ty,
                expected,
            );
            return None;
        }
        let value = self.adapt_to(value, expected);
        let call = self.local_delegate_write(storage, binding, value, name.span)?;
        out.extend(sink);
        Some(hir::StatementKind::Expr(call))
    }
}
