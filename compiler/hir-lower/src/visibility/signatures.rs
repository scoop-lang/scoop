//! Declaration-site checks for types exposed by the static lookup signature.

use super::*;

impl Lowerer {
    fn type_parameter_signature_types(
        &self,
        parameters: &[hir::TypeParamDecl],
    ) -> Vec<hir::TypeId> {
        let mut result = Vec::new();
        for parameter in parameters {
            if let Some(companion) = &parameter.companion {
                result.extend(companion.excluded_interfaces.iter().map(|bound| bound.ty));
                if let hir::TypeParamBounds::Nominal(bounds) = &companion.bounds {
                    result.extend(bounds.in_source_order().into_iter().map(|bound| bound.ty()));
                }
            }
            result.extend(parameter.excluded_interfaces.iter().map(|bound| bound.ty));
            for bound in parameter.nominal_bounds_in_source_order() {
                let ty = bound.ty();
                result.push(ty);
            }
        }
        result
    }

    pub(crate) fn check_signature_exposure(
        &mut self,
        access: &hir::DeclarationAccess,
        signature_types: &[hir::TypeId],
        span: ast::Span,
        declaration: &str,
    ) {
        if self.check_export_boundary(access, signature_types, span, declaration) {
            return;
        }
        self.check_signature_visibility(access, signature_types, span, declaration);
    }

    pub(crate) fn check_signature_visibility(
        &mut self,
        access: &hir::DeclarationAccess,
        signature_types: &[hir::TypeId],
        span: ast::Span,
        declaration: &str,
    ) {
        let mut dependencies = Vec::new();
        for &ty in signature_types {
            self.collect_type_dependencies(ty, &mut dependencies);
        }
        for (dependency, provided) in dependencies {
            if !self.access_domain_is_subset(&access.lookup.0, &provided) {
                let dependency_name = self.type_name(dependency);
                self.error(scoop_source::DiagnosticCode::E0410,
                    span,
                    format!(
                        "signature of {declaration} exposes type `{dependency_name}` outside its access domain"
                    ),
                );
            }
        }
    }

    pub(crate) fn validate_signature_exposure(&mut self) {
        let mut functions = self
            .signatures
            .iter()
            .filter(|(id, _)| self.function_accessor_kind(**id).is_none())
            .map(|(&id, signature)| {
                let mut types = self.type_parameter_signature_types(&signature.type_params);
                types.extend(signature.params.iter().map(|parameter| parameter.ty));
                types.extend(
                    signature
                        .context_parameters
                        .iter()
                        .map(|parameter| parameter.ty),
                );
                types.push(signature.return_ty);
                (id, types)
            })
            .collect::<Vec<_>>();
        if self.dynamic_exports.is_some() {
            functions
                .sort_by_key(|&(id, _)| (self.function_files[&id], self.functions[id].span.start));
        }
        for (id, types) in functions {
            self.current_file = self.function_files[&id];
            let access = self.functions[id].access.clone();
            let name = self.functions[id].name.clone();
            if self.dynamic_exports.is_some()
                && access.lookup.0 == hir::AccessDomain::universal()
                && (self.functions[id].is_suspend || !self.signatures[&id].type_params.is_empty())
            {
                self.error(
                    scoop_source::DiagnosticCode::E0410,
                    self.functions[id].span,
                    format!("generic and suspend functions cannot be exported: `{name}`"),
                );
            }
            self.check_signature_exposure(
                &access,
                &types,
                self.functions[id].span,
                &format!("function `{name}`"),
            );
        }

        let properties = self
            .properties
            .iter()
            .filter(|(_, property)| {
                !matches!(property.owner,
                hir::PropertyOwner::Class(owner) if self.classes[owner].effect.is_some())
            })
            .map(|(id, value)| {
                (
                    id,
                    value.ty,
                    value.span,
                    value.name.clone(),
                    value.access.clone(),
                    value.owner,
                )
            })
            .collect::<Vec<_>>();
        for (id, ty, span, name, access, owner) in properties {
            self.current_file = match owner {
                hir::PropertyOwner::TopLevel => self.property_files[&id],
                hir::PropertyOwner::Extension(_) => self.property_files[&id],
                hir::PropertyOwner::Class(owner) => self.class_files[&owner],
                hir::PropertyOwner::Struct(owner) => self.struct_files[&owner],
                hir::PropertyOwner::Enum(owner) => self.enum_files[&owner],
                hir::PropertyOwner::Interface(owner) => self.interface_files[&owner],
                hir::PropertyOwner::Object(owner) => self.object_files[&owner],
            };
            let mut signature_types = vec![ty];
            if let hir::PropertyOwner::Extension(extension) = owner {
                signature_types.insert(0, self.extension_properties[extension].receiver_ty);
                signature_types.extend(self.type_parameter_signature_types(
                    &self.extension_properties[extension].type_params,
                ));
            }
            let getter =
                self.property_getters[self.properties[id].capability.getter()].implementation;
            if let hir::PropertyAccessorImplementation::Body(function)
            | hir::PropertyAccessorImplementation::StorageBody(function)
            | hir::PropertyAccessorImplementation::AbstractSlot(function) = getter
            {
                signature_types.extend(
                    self.signatures[&function]
                        .context_parameters
                        .iter()
                        .map(|parameter| parameter.ty),
                );
            }
            self.check_signature_exposure(
                &access,
                &signature_types,
                span,
                &format!("property `{name}`"),
            );

            // The getter shares this lookup domain and a setter cannot
            // widen it. Their value types are the checked logical type.
        }

        let class_constructors = self
            .class_constructors
            .iter()
            .filter(|(_, constructor)| self.classes[constructor.owner].effect.is_none())
            .map(|(id, value)| {
                (
                    id,
                    value
                        .parameters
                        .iter()
                        .map(|parameter| parameter.ty)
                        .collect::<Vec<_>>(),
                    value.span,
                    self.classes[value.owner].name.clone(),
                    value.access.clone(),
                )
            })
            .collect::<Vec<_>>();
        for (id, types, span, owner, access) in class_constructors {
            self.current_file = self.class_files[&self.class_constructors[id].owner];
            self.check_signature_exposure(
                &access,
                &types,
                span,
                &format!("constructor of class `{owner}`"),
            );
        }

        let struct_constructors = self
            .struct_constructors
            .iter()
            .map(|(id, value)| {
                (
                    id,
                    value
                        .parameters
                        .iter()
                        .map(|parameter| parameter.ty)
                        .collect::<Vec<_>>(),
                    value.span,
                    self.structs[value.owner].name.clone(),
                    value.access.clone(),
                )
            })
            .collect::<Vec<_>>();
        for (id, types, span, owner, access) in struct_constructors {
            self.current_file = self.struct_files[&self.struct_constructors[id].owner];
            self.check_signature_exposure(
                &access,
                &types,
                span,
                &format!("constructor of struct `{owner}`"),
            );
        }

        self.validate_nominal_signature_exposure();
    }

    fn validate_nominal_signature_exposure(&mut self) {
        let structs = self
            .structs
            .iter()
            .map(|(id, value)| {
                let mut types = self.type_parameter_signature_types(&value.type_params);
                types.extend(value.semantic_fields().iter().map(|field| field.ty));
                types.extend(value.interfaces.iter().copied());
                (
                    id,
                    types,
                    value.span,
                    value.name.clone(),
                    value.access.clone(),
                )
            })
            .collect::<Vec<_>>();
        for (id, types, span, name, access) in structs {
            self.current_file = self.struct_files[&id];
            let declaration = hir::DeclarationAccess {
                declared: access.declared,
                lookup: access.lookup.clone(),
                slot: None,
            };
            self.check_signature_exposure(&declaration, &types, span, &format!("struct `{name}`"));
        }

        let enums = self
            .enums
            .iter()
            .map(|(id, value)| {
                let mut types = self.type_parameter_signature_types(&value.type_params);
                types.extend(
                    value
                        .variants
                        .iter()
                        .flat_map(|variant| variant.fields.iter().map(|field| field.ty)),
                );
                types.extend(value.interfaces.iter().copied());
                (
                    id,
                    types,
                    value.span,
                    value.name.clone(),
                    value.access.clone(),
                )
            })
            .collect::<Vec<_>>();
        for (id, types, span, name, access) in enums {
            self.current_file = self.enum_files[&id];
            let declaration = hir::DeclarationAccess {
                declared: access.declared,
                lookup: access.lookup.clone(),
                slot: None,
            };
            self.check_signature_exposure(&declaration, &types, span, &format!("enum `{name}`"));
        }

        let classes = self
            .classes
            .iter()
            .map(|(id, value)| {
                let mut types = self.type_parameter_signature_types(&value.type_params);
                types.extend(value.base_class);
                if matches!(value.effect, Some(hir::EffectDeclaration::Payload { .. })) {
                    types.extend(value.definition.fields.iter().map(|field| field.ty));
                }
                types.extend(value.interfaces.iter().copied());
                (
                    id,
                    types,
                    value.span,
                    value.name.clone(),
                    value.access.clone(),
                )
            })
            .collect::<Vec<_>>();
        for (id, types, span, name, access) in classes {
            self.current_file = self.class_files[&id];
            let declaration = hir::DeclarationAccess {
                declared: access.declared,
                lookup: access.lookup.clone(),
                slot: None,
            };
            let kind = if self.classes[id].effect.is_some() {
                "effect"
            } else {
                "class"
            };
            self.check_signature_exposure(&declaration, &types, span, &format!("{kind} `{name}`"));
        }

        let interfaces = self
            .interfaces
            .iter()
            .map(|(id, value)| {
                let mut types = self.type_parameter_signature_types(&value.type_params);
                types.extend(value.parents.iter().copied());
                (
                    id,
                    types,
                    value.span,
                    value.name.clone(),
                    value.access.clone(),
                )
            })
            .collect::<Vec<_>>();
        for (id, types, span, name, access) in interfaces {
            self.current_file = self.interface_files[&id];
            let declaration = hir::DeclarationAccess {
                declared: access.declared,
                lookup: access.lookup.clone(),
                slot: None,
            };
            self.check_signature_exposure(
                &declaration,
                &types,
                span,
                &format!("interface `{name}`"),
            );
        }
    }
}
