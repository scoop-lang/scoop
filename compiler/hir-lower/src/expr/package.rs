//! A package owns a dotted expression only when its first name is unbound.

use super::*;
use crate::imports::lookup::calls::ExpressionQualifierLookup;
use crate::imports::{CurrentUnitTarget, QualifiedPackagePrefix};

pub(crate) enum ExpressionPackage {
    Member(QualifiedPackagePrefix),
    Namespace(QualifiedPackagePrefix),
}

impl Lowerer {
    /// Return the package when this selector is its first declaration. Longer
    /// member chains lower their receiver normally, including calls and `?.`.
    pub(crate) fn expression_package_member(
        &mut self,
        receiver: &ast::Expr,
        name: &ast::Ident,
    ) -> Result<Option<QualifiedPackagePrefix>, ()> {
        match self.expression_package_prefix(receiver, name) {
            None => Ok(None),
            Some(ExpressionPackage::Member(prefix)) => Ok(Some(prefix)),
            Some(ExpressionPackage::Namespace(prefix)) => {
                self.error(
                    scoop_source::DiagnosticCode::E0405,
                    name.span,
                    format!("`{}` names a package, not a value", prefix.name()),
                );
                Err(())
            }
        }
    }

    pub(crate) fn expression_package_prefix<'a>(
        &self,
        mut receiver: &'a ast::Expr,
        name: &'a ast::Ident,
    ) -> Option<ExpressionPackage> {
        if !self.source_is_current_cone(self.current_file) {
            return None;
        }
        let mut path = Vec::new();
        while let ast::Expr::FieldAccess(access) = receiver {
            if access.navigation != ast::Navigation::Direct {
                return None;
            }
            path.push(access.selector.identifier());
            receiver = &access.receiver;
        }
        let ast::Expr::Var(root) = receiver else {
            return None;
        };
        if self.lexical_or_member_value_blocks_type_qualifier(&root.text)
            || self.release_has_field_name(&root.text)
            || self
                .type_params_in_scope
                .iter()
                .any(|p| p.name == root.text)
            || self.lexical_nested_nominal_target(&root.text).is_some()
            || !matches!(
                self.lookup_expression_qualifier(root),
                ExpressionQualifierLookup::Missing
            )
        {
            return None;
        }
        let length = path.len() + 2;
        let segments = std::iter::once(root)
            .chain(path.into_iter().rev())
            .chain(std::iter::once(name));
        let prefix = self.qualified_package_prefix(segments)?;
        if prefix.consumed() < length - 1 {
            return None;
        }
        Some(if prefix.consumed() == length {
            ExpressionPackage::Namespace(prefix)
        } else {
            ExpressionPackage::Member(prefix)
        })
    }

    pub(super) fn lower_package_call(
        &mut self,
        package: &QualifiedPackagePrefix,
        name: &ast::Ident,
        site: CallSite<'_>,
        sink: &mut Vec<hir::Statement>,
        expected: Option<TypeId>,
    ) -> Option<hir::Expr> {
        let mut imports =
            self.package_import_layer(package, &name.text, scoop_identity::BindingNamespace::Value);
        self.filter_rejected_callables(&mut imports);
        let had_candidates =
            !imports.bindings.is_empty() || !imports.dependency_bindings.is_empty();
        let mut has_value = false;
        // Classify declarations before materializing a value. Const initializers
        // can call a function while a property of the same name is still pending.
        imports.bindings.retain(|id| {
            let declaration = self.imports.binding(*id);
            match declaration.target {
                CurrentUnitTarget::Object(_)
                | CurrentUnitTarget::Property(_)
                | CurrentUnitTarget::SourceProperty(_) => {
                    has_value |= self.access_domain_allows(&declaration.access.0);
                    false
                }
                _ => true,
            }
        });
        imports
            .dependency_bindings
            .retain(|binding| match binding.target() {
                hir::ImportedTarget::Property(_) | hir::ImportedTarget::ObjectValue(_) => {
                    has_value = true;
                    false
                }
                hir::ImportedTarget::Function(_)
                | hir::ImportedTarget::GenericFunction(_)
                | hir::ImportedTarget::EnumVariant(_) => true,
                _ => false,
            });
        let layer = self.accessible_named_call_layer(self.imported_named_call_layer(imports));
        let unavailable = self.unavailable_named_call_candidates(&layer.unavailable);
        if self.report_unavailable_lookup(name, &unavailable) {
            return None;
        }
        let functions = layer.candidates;
        if !functions.is_empty() {
            let call = ast::CallExpr {
                callee: name.clone(),
                type_args: site.type_args.to_vec(),
                args: site.args.to_vec(),
                span: site.span,
            };
            let mut state = self.probe_state();
            let mut setup = Vec::new();
            match state
                .lower_named_function_partition(&functions, layer.kind, &call, &mut setup, expected)
            {
                Ok(Some(expression)) => {
                    return Some(self.commit_expr_layer(
                        SuccessfulExprLayer {
                            state,
                            sink: setup,
                            expression,
                        },
                        sink,
                    ));
                }
                Err(()) => {
                    self.commit_layer_diagnostics(&state);
                    return None;
                }
                Ok(None) if !has_value && state.diagnostics.len() > self.diagnostics.len() => {
                    self.commit_layer_diagnostics(&state);
                    return None;
                }
                Ok(None) => {}
            }
        }
        if has_value {
            if self.constant_call_context.as_ref().is_some_and(|context| {
                context.file == self.current_file && context.span == site.span
            }) {
                self.error(
                    scoop_source::DiagnosticCode::E1518,
                    name.span,
                    "const initializer cannot invoke a runtime value".into(),
                );
                return None;
            }
            let value = self.resolve_package_value(package, name)?;
            let callee = self.lower_resolved_value_target(name, value, None)?;
            return self.lower_value_invoke(callee, site, sink, expected, false);
        }
        if layer.suppressed_callables.is_empty() {
            let (code, message) = if had_candidates && functions.is_empty() {
                (
                    scoop_source::DiagnosticCode::E0403,
                    format!("function `{}` is not accessible here", name.text),
                )
            } else {
                (
                    scoop_source::DiagnosticCode::E0401,
                    format!(
                        "package `{}` has no visible function `{}`",
                        package.name(),
                        name.text
                    ),
                )
            };
            self.error(code, name.span, message);
        }
        None
    }
}
