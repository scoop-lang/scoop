use super::*;

impl Lowerer {
    pub(super) fn initialize_entry_failures(
        &mut self,
        defined: Option<&hir::CompilerExceptionCore>,
    ) {
        let types = match &self.core {
            crate::CoreLoweringAuthority::Defined => {
                let Some(core) = defined else {
                    return;
                };
                [core.recoverable_exception, core.resource_use_exception].map(|id| {
                    self.class_applications[self.classes[id].self_application].canonical_type
                })
            }
            crate::CoreLoweringAuthority::Imported(protocols) => {
                let exceptions = protocols.exceptions();
                let identities = [
                    exceptions.recoverable_exception().persistent(),
                    exceptions.resource_use_exception().persistent(),
                ];
                let [Ok(recoverable), Ok(resource)] = identities.map(|id| {
                    self.imported_signature_type(&scoop_identity::SignatureTypeKey::Nominal(id))
                        .inspect_err(|error| {
                            self.error(
                                DiagnosticCode::E1403,
                                Span::new(0, 0),
                                format!("cannot resolve entry exception: {error:?}"),
                            );
                        })
                }) else {
                    return;
                };
                [recoverable, resource]
            }
        };
        self.effect_rows.default_failures = self
            .exception_set(types[0], false)
            .union(&self.exception_set(types[1], false));
    }
}
