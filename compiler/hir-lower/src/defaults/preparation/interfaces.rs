use super::*;

impl Lowerer {
    pub(crate) fn pending_default_interfaces(&self) -> usize {
        self.default_preparation.export_order.len()
    }

    pub(crate) fn finish_export_parameter_interfaces(&mut self) {
        self.finish_export_parameter_interfaces_from(0);
    }

    pub(crate) fn finish_export_parameter_interfaces_from(&mut self, start: usize) {
        let owners = self.default_preparation.export_order.split_off(start);
        let outer_file = self.current_file;
        for &owner in &owners {
            let owner = lowering::source_owner(owner);
            self.current_file = self.default_preparation.recipes[&owner].file;
            self.prepare_parameter_defaults(owner);
        }
        for owner in owners {
            let source_owner = lowering::source_owner(owner);
            let recipe = self.default_preparation.recipes[&source_owner].clone();
            self.current_file = recipe.file;
            let mut parameters = Vec::with_capacity(recipe.sources.len());
            let mut complete = true;
            for (index, parameter) in recipe.sources.iter().enumerate() {
                let shape = self.source_parameter_calling(
                    source_owner,
                    index,
                    parameter.ty,
                    &parameter.calling,
                );
                let calling = match shape {
                    ValueParameterCalling::Required => hir::ExportParameterCalling::Required {
                        value_type: parameter.ty,
                    },
                    ValueParameterCalling::Default(DefaultArgumentSource::Ready(
                        DefaultExprTemplateRef::Export(source),
                    )) => hir::ExportParameterCalling::Default {
                        value_type: parameter.ty,
                        source,
                    },
                    ValueParameterCalling::Vararg {
                        element_type,
                        array_type,
                        omission: VarargOmission::EmptyArray,
                    } => {
                        let parameter_type = self.export_vararg_parameter_types.alloc(
                            hir::ExportVarargParameterType {
                                element_type,
                                array_type,
                            },
                        );
                        hir::ExportParameterCalling::Vararg {
                            parameter_type,
                            omission: hir::ExportVarargOmission::EmptyArray,
                        }
                    }
                    ValueParameterCalling::Vararg {
                        element_type,
                        array_type,
                        omission:
                            VarargOmission::Default(DefaultArgumentSource::Ready(
                                DefaultExprTemplateRef::Export(source),
                            )),
                    } => {
                        let parameter_type = self.export_vararg_parameter_types.alloc(
                            hir::ExportVarargParameterType {
                                element_type,
                                array_type,
                            },
                        );
                        hir::ExportParameterCalling::Vararg {
                            parameter_type,
                            omission: hir::ExportVarargOmission::Default(source),
                        }
                    }
                    ValueParameterCalling::Default(source)
                    | ValueParameterCalling::Vararg {
                        omission: VarargOmission::Default(source),
                        ..
                    } => {
                        if matches!(
                            source,
                            DefaultArgumentSource::Ready(DefaultExprTemplateRef::Local(_))
                        ) {
                            self.error(
                                scoop_source::DiagnosticCode::ICE0501,
                                parameter.name.span,
                                "local template in exported default".into(),
                            );
                        }
                        complete = false;
                        continue;
                    }
                };
                parameters.push(hir::ExportValueParameter {
                    name: parameter.name.text.clone(),
                    calling,
                    origin: self.definition_origin(parameter.name.span),
                });
            }
            if complete {
                self.source_parameter_interfaces
                    .push(hir::ExportParameterInterface {
                        owner,
                        receiver: recipe.context.receiver.map(|(ty, _)| ty),
                        parameters,
                    });
            }
        }
        self.current_file = outer_file;
    }
}
