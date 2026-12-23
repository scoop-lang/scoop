//! Importable extensions are candidates, not part of nominal inheritance.
use super::*;
use scoop_identity::{CallableTemplateOrigin as Callable, PropertyOwner};

pub(super) struct Extension {
    origin: Callable,
    declaration: Value,
}

impl View<'_> {
    pub(in crate::queries::exports) fn collect_extensions(
        &mut self,
        world: &hir::ImportedSemanticWorld,
        provider: ConeIdentity,
    ) -> Result<(), ResponseError> {
        let mut extensions = Vec::new();
        for path in world.direct_packages().paths() {
            self.check()?;
            let package = package_name(path);
            let groups = world
                .direct_package(path)
                .expect("indexed package")
                .snapshot_filtered(|id| id == provider);
            for group in groups {
                let name = group.name().as_str();
                if group.namespace() != BindingNamespace::Value || !self.matches(name) {
                    continue;
                }
                for binding in group.targets() {
                    self.check()?;
                    let (origin, mut declaration) = match binding.target().persistent() {
                        BindableEntity::ExtensionProperty(id) => {
                            let property = world
                                .property(PropertyOwner::ExtensionProperty(id))
                                .ok_or_else(|| failed("missing exported extension property"))?;
                            let capability = property.record().capability();
                            let writable = capability.setter_access()
                                == Some(hir::PropertySetterPublicAccessV1::Public);
                            let p = self
                                .inspector()
                                .api
                                .extension_property(id)
                                .map_err(|e| failed(e.message))?;
                            let routes = routes(self.project, world, binding)?;
                            let mut types = self.types(&p.binders);
                            let mut value = json!({"kind":"extensionProperty","id":id.to_string(),"name":p.name,
                                "routes":routes,
                                "typeParameters":types.constraints()?,"receiver":types.ty(p.receiver)?,
                                "type":types.ty(p.value_type)?,"readable":true,"writable":writable});
                            self.metadata(
                                &mut value,
                                Target::Imported(hir::AnnotationTargetV1::ExtensionProperty(id)),
                                &p.origin,
                            )?;
                            (Callable::Accessor(capability.getter()), value)
                        }
                        entity => {
                            let origin = match entity {
                                BindableEntity::Function(id) => Callable::Function(id),
                                BindableEntity::GenericFunction(id) => {
                                    Callable::GenericFunction(id)
                                }
                                _ => continue,
                            };
                            if !world.callable(origin).is_some_and(|c| {
                                c.record().owner() == hir::PublicDeclarationOwnerV1::Extension
                            }) {
                                continue;
                            }
                            let value = self
                                .function(world, binding)?
                                .ok_or_else(|| failed("missing exported extension"))?;
                            (origin, value)
                        }
                    };
                    declaration["path"] = json!(if package.is_empty() {
                        name.to_owned()
                    } else {
                        format!("{package}.{name}")
                    });
                    extensions.push(Extension {
                        origin,
                        declaration,
                    });
                }
            }
        }
        self.inspector().extensions = Some(extensions);
        Ok(())
    }

    pub(super) fn applicable_extensions(
        &mut self,
        ty: &ImportedType,
    ) -> Result<Option<Vec<Value>>, ResponseError> {
        let inspector = self.members.as_mut().expect("members query");
        let Some(extensions) = &inspector.extensions else {
            return Ok(None);
        };
        let mut results = Vec::new();
        for extension in extensions {
            self.cancellation
                .check()
                .and_then(|_| self.snapshot.check_cancelled())
                .map_err(|_| semantic::cancelled())?;
            if inspector
                .api
                .extension_applies(ty, extension.origin)
                .map_err(|e| failed(e.message))?
            {
                results.push(extension.declaration.clone());
            }
        }
        Ok(Some(results))
    }
}
