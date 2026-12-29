//! In an override, the inherited signature uses the declaring owner's
//! parameter positions. Follow the same parent applications as a call
//! through that owner before checking parameter and result variance.
use super::*;
use hir::ImportedCallableSource;

impl Lowerer {
    fn inherited_owner_value(&mut self, id: FunctionId, owner: TypeId) -> Option<Value> {
        if matches!(self.erased_value(owner), Value::Plain) {
            return None;
        }
        let receiver = self.functions[id].method?.owner;
        let mut view = self.erased_value(receiver);
        self.project_nominal_value(receiver, owner, &mut view, self.functions[id].span, true);
        (!matches!(view, Value::Plain)).then_some(view)
    }

    pub(in crate::effect_rows) fn refine_local_slot(
        &mut self,
        id: FunctionId,
        parent: FunctionId,
        arguments: &[TypeId],
        slot: &mut Contract,
    ) {
        if arguments.is_empty() {
            return;
        }
        let Some(method) = self.functions[parent].method else {
            return;
        };
        let owner = self.instantiate_ty(method.owner, arguments);
        let Some(view) = self.inherited_owner_value(id, owner) else {
            return;
        };
        let declaration = &self.functions[parent];
        for (param, value) in declaration
            .params
            .iter()
            .rev()
            .zip(slot.params.iter_mut().rev())
        {
            self.apply_value_arguments(param.ty, value, &view);
        }
        self.apply_value_arguments(declaration.return_ty, &mut slot.result, &view);
    }

    pub(in crate::effect_rows) fn refine_imported_slot(
        &mut self,
        id: FunctionId,
        owner: TypeId,
        parent: &hir::ImportedCallableDeclaration,
        slot: &mut Contract,
    ) -> Result<(), ast::Diagnostic> {
        let Some(view) = self.inherited_owner_value(id, owner) else {
            return Ok(());
        };
        let template = self
            .nominal_application(owner)
            .expect("an overridden member has a nominal owner")
            .template;
        let span = self.functions[id].span;
        let diagnostic = |error: crate::imported_core::ImportedSignatureTypeError| {
            ast::Diagnostic::at(
                DiagnosticCode::E1403,
                span,
                error.diagnostic("inherited callback signature"),
            )
        };
        // Recover the declaration's slots, not the erased, already-applied
        // types. Method binders keep their own positions after the owner.
        let parameters = self
            .imported_callable_owner_parameters(template)
            .map_err(diagnostic)?;
        let binders = self.query_imported_method_binders(parent, &parameters, span)?;
        let bindings = self.query_signature_bindings(parameters.len(), &binders);
        let interface = parent.interface();
        for (param, value) in interface
            .parameters()
            .parameters()
            .iter()
            .rev()
            .zip(slot.params.iter_mut().rev())
        {
            let ty = self
                .imported_signature_type_with_bindings(param.value_type(), &bindings)
                .map_err(diagnostic)?;
            self.apply_value_arguments(ty, value, &view);
        }
        let ty = self
            .imported_signature_type_with_bindings(interface.result(), &bindings)
            .map_err(diagnostic)?;
        self.apply_value_arguments(ty, &mut slot.result, &view);
        Ok(())
    }
}
