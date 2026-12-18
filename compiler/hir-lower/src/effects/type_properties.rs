//! Structural type-property classification shared by effect validation.

use std::collections::HashSet;

use scoop_hir as hir;

use crate::Lowerer;

/// Type arguments in a generic aggregate are expressed in the caller's
/// parameter namespace. Chaining environments lets structural classification
/// substitute nested generic fields without interning synthetic HIR types.
struct TypeEnvironment<'a> {
    bindings: Vec<(hir::TypeParamId, hir::TypeId)>,
    parent: Option<&'a TypeEnvironment<'a>>,
}

impl<'a> TypeEnvironment<'a> {
    fn resolve(
        &'a self,
        parameter: hir::TypeParamId,
    ) -> Option<(hir::TypeId, Option<&'a TypeEnvironment<'a>>)> {
        if let Some(argument) = self
            .bindings
            .iter()
            .find_map(|(candidate, argument)| (*candidate == parameter).then_some(*argument))
        {
            return Some((argument, self.parent));
        }
        self.parent?.resolve(parameter)
    }
}

impl Lowerer {
    pub(crate) fn is_gc_free(&self, ty: hir::TypeId) -> bool {
        self.gc_free_requirements(ty)
            .is_some_and(|requirements| requirements.is_empty())
    }

    pub(super) fn gc_free_requirements(
        &self,
        ty: hir::TypeId,
    ) -> Option<HashSet<hir::TypeParamId>> {
        self.gc_free_requirements_inner(ty, None, &mut HashSet::new(), false)
            .ok()
    }

    pub(super) fn gc_free_layout(
        &self,
        ty: hir::TypeId,
    ) -> Result<HashSet<hir::TypeParamId>, String> {
        self.gc_free_requirements_inner(ty, None, &mut HashSet::new(), true)
    }

    fn gc_free_requirements_inner(
        &self,
        ty: hir::TypeId,
        environment: Option<&TypeEnvironment<'_>>,
        visiting: &mut HashSet<hir::TypeId>,
        describe: bool,
    ) -> Result<HashSet<hir::TypeParamId>, String> {
        let cause = || {
            if describe {
                self.type_name(ty)
            } else {
                String::new()
            }
        };
        match &self.types[ty] {
            hir::Type::Unit
            | hir::Type::Integer(_)
            | hir::Type::Boolean
            | hir::Type::Ptr(_)
            | hir::Type::FunPtr(_)
            | hir::Type::GcLeafFunPtr(_) => Ok(HashSet::new()),
            hir::Type::Companion(_)
            | hir::Type::String
            | hir::Type::Class(..)
            | hir::Type::Interface(_)
            | hir::Type::Any
            | hir::Type::Function(_) => Err(cause()),
            hir::Type::Tuple(elements) => {
                let mut requirements = HashSet::new();
                for (index, element) in elements.iter().enumerate() {
                    requirements.extend(
                        self.gc_free_requirements_inner(*element, environment, visiting, describe)
                            .map_err(|path| {
                                if describe {
                                    format!("[{index}] -> {path}")
                                } else {
                                    path
                                }
                            })?,
                    );
                }
                Ok(requirements)
            }
            hir::Type::Param(index) => match environment {
                Some(environment) => {
                    let (argument, parent) = environment
                        .resolve(*index)
                        .expect("the complete type environment binds every referenced parameter");
                    self.gc_free_requirements_inner(argument, parent, visiting, describe)
                }
                None => Ok(HashSet::from([*index])),
            },
            hir::Type::Struct(application) => {
                let application = &self.struct_applications[*application];
                let id = application.template;
                if !visiting.insert(ty) {
                    return Err(cause());
                }
                if let hir::StructApplicationRepresentation::Intrinsic(
                    hir::IntrinsicTypeRepresentation::MaybeUninit { value },
                ) = application.representation
                {
                    let result =
                        self.gc_free_requirements_inner(value, environment, visiting, describe);
                    visiting.remove(&ty);
                    return result;
                }
                let nested = TypeEnvironment {
                    bindings: self
                        .struct_definition(id)
                        .type_params
                        .iter()
                        .zip(application.arguments.iter().copied())
                        .map(|(parameter, argument)| (parameter.id, argument))
                        .collect(),
                    parent: environment,
                };
                let mut requirements = HashSet::new();
                for (variant, field) in self
                    .struct_definition(id)
                    .semantic_fields()
                    .iter()
                    .map(|f| ("", f))
                {
                    let nested_fields = self
                        .gc_free_requirements_inner(field.ty, Some(&nested), visiting, describe)
                        .map_err(|path| {
                            if !describe {
                                return path;
                            }
                            if variant.is_empty() {
                                format!("{}.{} -> {path}", self.type_name(ty), field.name)
                            } else {
                                format!(
                                    "{}.{}.{} -> {path}",
                                    self.type_name(ty),
                                    variant,
                                    field.name
                                )
                            }
                        })?;
                    requirements.extend(nested_fields);
                }
                visiting.remove(&ty);
                Ok(requirements)
            }
            hir::Type::Enum(application) => {
                let application = &self.enum_applications[*application];
                let id = application.template;
                if !visiting.insert(ty) {
                    return Err(cause());
                }
                let nested = TypeEnvironment {
                    bindings: self
                        .enum_definition(id)
                        .type_params
                        .iter()
                        .zip(application.arguments.iter().copied())
                        .map(|(parameter, argument)| (parameter.id, argument))
                        .collect(),
                    parent: environment,
                };
                let mut requirements = HashSet::new();
                for (variant, field) in self
                    .enum_definition(id)
                    .variants
                    .iter()
                    .flat_map(|v| v.fields.iter().map(move |f| (v.name.as_str(), f)))
                {
                    let nested_fields = self
                        .gc_free_requirements_inner(field.ty, Some(&nested), visiting, describe)
                        .map_err(|path| {
                            if !describe {
                                return path;
                            }
                            if variant.is_empty() {
                                format!("{}.{} -> {path}", self.type_name(ty), field.name)
                            } else {
                                format!(
                                    "{}.{}.{} -> {path}",
                                    self.type_name(ty),
                                    variant,
                                    field.name
                                )
                            }
                        })?;
                    requirements.extend(nested_fields);
                }
                visiting.remove(&ty);
                Ok(requirements)
            }
        }
    }
}
