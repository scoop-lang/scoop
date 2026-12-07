//! Selected interface implementations used without materializing provider tables.
use super::*;

pub(crate) type InterfaceTargets = HashMap<(mir::ClassId, mir::InterfaceId, u32), InterfaceTarget>;

#[derive(Clone)]
pub(crate) struct InterfaceTarget {
    pub callee: mir::DispatchCallee,
    pub unbox: bool,
}

impl Lowerer {
    pub(crate) fn interface_targets(&mut self, module: &hir::Module) -> InterfaceTargets {
        let mut targets = InterfaceTargets::new();
        let boxes = self
            .boxed
            .entries
            .iter()
            .map(|entry| (entry.class, entry.payload.clone()))
            .collect::<Vec<_>>();
        for (class, payload) in boxes {
            let implementations = if let mir::Type::Enum(id, _) = payload {
                module.enums[self.enums.hir_ids[&id]]
                    .interface_implementations
                    .clone()
            } else {
                let Some(exact) = self.source_exact_types.get(&payload) else {
                    continue;
                };
                let Some(source) = module.structs.values().find(|source| {
                    module.exact_type_identities[source.canonical_type].id()
                        == exact.identity_record().id()
                }) else {
                    continue;
                };
                source.interface_implementations.clone()
            };
            self.collect_interface_targets(module, class, &implementations, true, &mut targets);
        }
        for (source, declaration) in module.classes.iter() {
            self.collect_interface_targets(
                module,
                self.class_map[&source],
                &declaration.interface_implementations,
                false,
                &mut targets,
            );
        }
        targets
    }

    fn collect_interface_targets(
        &mut self,
        module: &hir::Module,
        class: mir::ClassId,
        implementations: &[hir::InterfaceImplementation],
        unbox: bool,
        targets: &mut InterfaceTargets,
    ) {
        // Local class tables already include any receiver or variance adapters.
        // An imported class keeps its physical itables in the provider.
        let provider_class = !unbox && self.classes[class].itables.is_empty();
        for implementation in implementations {
            let interface = self.interfaces.mir_id(implementation.interface);
            for method in &implementation.methods {
                let callee = match method.target {
                    hir::InterfaceImplementationTarget::Imported(source)
                        if provider_class || module.imported_intrinsics.contains_key(&source) =>
                    {
                        let Some(callable) = self
                            .imported_dependency_callable_map
                            .get(&source)
                            .and_then(ImportedCallableTarget::external)
                        else {
                            continue;
                        };
                        mir::DispatchCallee::External(callable)
                    }
                    hir::InterfaceImplementationTarget::Method(source)
                        if matches!(
                            module.functions[source].kind,
                            hir::FunctionKind::Intrinsic(_)
                        ) =>
                    {
                        mir::DispatchCallee::User(self.interface_method_entry(module, source))
                    }
                    hir::InterfaceImplementationTarget::Method(source) if provider_class => {
                        let Some(&function) = self.function_map.get(&source) else {
                            continue;
                        };
                        mir::DispatchCallee::User(function)
                    }
                    _ => continue,
                };
                targets.insert(
                    (class, interface, method.slot.into_raw()),
                    InterfaceTarget { callee, unbox },
                );
            }
        }
    }
}
