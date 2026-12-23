use super::*;
use scoop_identity::{PersistentExtensionPropertyId, PropertyOwner};

pub struct ImportedExtensionProperty {
    pub name: String,
    pub receiver: hir::TypeId,
    pub value_type: hir::TypeId,
    pub binders: hir::SemanticDeclarationBinders,
    pub origin: hir::SemanticSourceLocation,
}

impl ImportedApi {
    /// This is a declaration candidate, independent of the consumer's imports.
    /// Use the same inference and bound check as member completion.
    pub fn extension_applies(
        &mut self,
        receiver: &ImportedType,
        origin: Callable,
    ) -> Result<bool, Diagnostic> {
        let declaration = self
            .catalog()
            .callable_declaration(origin)
            .map_err(failure)?;
        self.lowerer
            .in_type_context((&receiver.binders).into(), |lowerer| {
                lowerer
                    .imported_extension_receiver_applicable(&declaration, receiver.ty)
                    .map_err(|_| failure("cannot resolve extension receiver"))
            })
    }

    pub fn extension_property(
        &mut self,
        id: PersistentExtensionPropertyId,
    ) -> Result<ImportedExtensionProperty, Diagnostic> {
        let property = PropertyOwner::ExtensionProperty(id);
        let catalog = self.catalog();
        let record = catalog
            .property_declaration(property)
            .ok_or_else(|| failure("missing extension property"))?;
        let getter = catalog
            .callable_declaration(Callable::Accessor(record.accessors().getter()))
            .map_err(failure)?;
        let name = catalog
            .property_name(property)
            .ok_or_else(|| failure("missing property name"))?
            .to_owned();
        let origin = imported_location(
            catalog
                .property_definition_origin(property)
                .ok_or_else(|| failure("missing property origin"))?,
        )?;
        let callable = self
            .lowerer
            .query_imported_method_binders(&getter, &[], origin.span)?;
        let bindings = self.lowerer.query_signature_bindings(0, &callable);
        let signature = getter.interface();
        let receiver = signature
            .receiver()
            .ok_or_else(|| failure("missing extension receiver"))?;
        let receiver = self
            .lowerer
            .imported_signature_type_with_bindings(receiver, &bindings)
            .map_err(|e| failure(e.diagnostic("extension receiver")))?;
        let value_type = self
            .lowerer
            .imported_signature_type_with_bindings(signature.result(), &bindings)
            .map_err(|e| failure(e.diagnostic("extension property")))?;
        Ok(ImportedExtensionProperty {
            name,
            receiver,
            value_type,
            binders: hir::SemanticDeclarationBinders {
                owner: vec![],
                callable,
            },
            origin,
        })
    }
}
