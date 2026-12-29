use super::*;

pub(in crate::request::preflight) struct CurrentConeHir {
    pub hir: scoop_hir::DependencyHirOutput,
    pub generated_sources: Vec<scoop_hir::GeneratedMethodSource>,
    pub generator_warnings: Vec<scoop_ast::SourceDiagnostic>,
    pub used_generators: Vec<scoop_protocol::GeneratorToolInputV1>,
    pub compiler_inputs: Vec<scoop_protocol::CompilerInputV1>,
}

impl CurrentConeHir {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::request::preflight) fn lower_with_documentation(
        requested: scoop_identity::RequestedConeKind,
        parsed: &scoop_ast::CurrentConeParsedSources,
        exports: &super::super::c_exports::Expansion,
        source_target: scoop_identity::SourceTarget,
        protocols: scoop_hir_lower::CoreProtocolInput,
        world: &scoop_hir::ImportedSemanticWorld<'_>,
        source_names: std::collections::BTreeMap<scoop_identity::ConeIdentity, String>,
        documentation: bool,
        deny_unhandled_throw: bool,
        export_ir: scoop_hir::IrTemplateExport,
        programs: &scoop_toolchain::GeneratorPrograms,
        inputs: std::sync::Arc<scoop_toolchain::CompileTimeInputs>,
    ) -> Result<Self, CurrentConeHirStageError> {
        let mut sources = scoop_hir_lower::CurrentConeSources::try_new(parsed, protocols, world)
            .map_err(CurrentConeHirStageError::Input)?
            .with_source_target(source_target)
            .with_source_names(source_names)
            .with_unhandled_throw_error(deny_unhandled_throw)
            .with_ir_template_export(export_ir)
            .with_compile_time_inputs(inputs.clone());
        if documentation {
            sources = sources
                .with_documentation(
                    parsed
                        .iter()
                        .map(|source| scoop_ast::IdentifiedSourceDocumentation {
                            source: source.source().identity().clone(),
                            documentation: scoop_doc::prepare_source(
                                source.source().ast(),
                                source.text().text(),
                            ),
                        })
                        .collect(),
                )
                .map_err(CurrentConeHirStageError::Input)?;
        }
        let mut generator = crate::generation::ExternalGenerator::new(programs);
        let result =
            scoop_hir_lower::lower_current_cone_with_generator(requested, &sources, &mut generator);
        let hir = finish_lowering(result, parsed, &mut generator, exports)?;
        Ok(Self {
            hir,
            generated_sources: generator.sources,
            generator_warnings: crate::CurrentConeDiagnosticSet::bind_local(
                generator.warnings,
                parsed,
            )
            .map_err(CurrentConeHirStageError::Diagnostics)?,
            used_generators: generator.used,
            compiler_inputs: inputs.compiler_inputs(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn lower_tests(
        requested: scoop_identity::RequestedConeKind,
        sources: &scoop_ast::CurrentConeParsedSources,
        source_target: scoop_identity::SourceTarget,
        protocols: scoop_hir_lower::CoreProtocolInput,
        world: &scoop_hir::ImportedSemanticWorld<'_>,
        source_names: std::collections::BTreeMap<scoop_identity::ConeIdentity, String>,
        test_dependencies: std::collections::BTreeSet<scoop_identity::ConeIdentity>,
        export_ir: scoop_hir::IrTemplateExport,
        programs: &scoop_toolchain::GeneratorPrograms,
        inputs: std::sync::Arc<scoop_toolchain::CompileTimeInputs>,
    ) -> Result<Self, CurrentConeHirStageError> {
        let parsed_sources = sources;
        let sources = scoop_hir_lower::CurrentConeSources::try_new(sources, protocols, world)
            .map_err(CurrentConeHirStageError::Input)?
            .with_source_target(source_target)
            .with_source_names(source_names)
            .with_ir_template_export(export_ir)
            .with_compile_time_inputs(inputs.clone())
            .with_test_dependencies(test_dependencies)
            .map_err(CurrentConeHirStageError::Input)?;
        let mut generator = crate::generation::ExternalGenerator::new(programs);
        let result = scoop_hir_lower::lower_current_tests_with_generator(
            requested,
            &sources,
            &mut generator,
        );
        let hir = finish_lowering(result, parsed_sources, &mut generator, &Default::default())?;
        Ok(Self {
            hir,
            generated_sources: generator.sources,
            generator_warnings: crate::CurrentConeDiagnosticSet::bind_local(
                generator.warnings,
                parsed_sources,
            )
            .map_err(CurrentConeHirStageError::Diagnostics)?,
            used_generators: generator.used,
            compiler_inputs: inputs.compiler_inputs(),
        })
    }
}

fn finish_lowering(
    result: Result<scoop_hir::DependencyHirOutput, scoop_hir_lower::CurrentHirFailure>,
    parsed: &scoop_ast::CurrentConeParsedSources,
    generator: &mut crate::generation::ExternalGenerator<'_>,
    exports: &super::super::c_exports::Expansion,
) -> Result<scoop_hir::DependencyHirOutput, CurrentConeHirStageError> {
    result.map_err(|failure| {
        let warnings = crate::CurrentConeDiagnosticSet::bind_local(
            std::mem::take(&mut generator.warnings),
            parsed,
        );
        match warnings {
            Ok(warnings) => {
                CurrentConeHirStageError::Lowering(super::errors::CurrentHirDiagnostics::new(
                    failure,
                    warnings,
                    parsed,
                    &generator.sources,
                    exports,
                ))
            }
            Err(error) => CurrentConeHirStageError::Diagnostics(error),
        }
    })
}
