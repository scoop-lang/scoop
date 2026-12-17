use super::*;
use scoop_identity::SignatureTypeKey;

impl Lowerer {
    pub(crate) fn prepare_imported_foreign_callback_protocol(&mut self) -> Result<(), String> {
        let crate::CoreLoweringAuthority::Imported(core) = &self.core else {
            return Ok(());
        };
        let native = core
            .native()
            .ok_or("foreign callbacks require a native target")?;
        let mode = native.mode().persistent();
        let state = native.state().persistent();
        let throwable = core.exceptions().throwable().persistent();
        let option = core.option().option().persistent();
        for signature in [
            SignatureTypeKey::Nominal(mode),
            SignatureTypeKey::Nominal(state),
            SignatureTypeKey::NominalApplication {
                origin: option,
                arguments: scoop_identity::NonEmptyVec::from_first(
                    SignatureTypeKey::Nominal(throwable),
                    [],
                ),
            },
        ] {
            self.imported_signature_type(&signature)
                .map_err(|error| error.diagnostic("foreign callback protocol type"))?;
        }
        Ok(())
    }
}
