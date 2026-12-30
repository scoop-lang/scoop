//! Current-Cone source lowering against the shared dependency semantic world.

use crate::pipeline::cancellation::{self, FrontendCancellation, PhaseFailure};
use scoop_ast::{Diagnostic, SourceDiagnostic, Span};
use scoop_hir as hir;
use scoop_source::bind_diagnostics;

use crate::{
    CoreProtocolInput, CurrentConeSources, IntrinsicDeclarationPolicy, Lowerer, finish_output,
    materialize_current_sources, seal_export_output, select_cone_output_kind,
};

/// Lowers current sources against one validated dependency semantic world.
pub fn lower_current_cone(
    requested: scoop_identity::RequestedConeKind,
    input: &CurrentConeSources<'_, '_>,
) -> Result<hir::DependencyHirOutput, Vec<SourceDiagnostic>> {
    lower_current_mode(requested, input, false, None)
}

/// Completes source HIR without creating LocalConcrete HIR or machine instances.
pub fn lower_current_export(
    requested: scoop_identity::RequestedConeKind,
    input: &CurrentConeSources<'_, '_>,
) -> Result<hir::DependencyExportHirOutput, Vec<SourceDiagnostic>> {
    with_current_source_diagnostics(input, || {
        lower_current_export_inner(
            requested,
            input,
            false,
            None,
            None,
            &cancellation::uninterrupted,
        )
        .map_err(PhaseFailure::into_diagnostics)
    })
}

/// Checks a source dependency while allowing its owning editor request to stop.
pub fn lower_current_export_with_cancellation(
    requested: scoop_identity::RequestedConeKind,
    input: &CurrentConeSources<'_, '_>,
    is_cancelled: impl Fn() -> bool + 'static,
) -> Result<hir::DependencyExportHirOutput, crate::EditingAnalysisError> {
    let cancellation = FrontendCancellation::new(is_cancelled);
    let result = lower_current_export_inner(
        requested,
        input,
        false,
        None,
        Some(cancellation.clone()),
        &|| cancellation.check(),
    );
    if cancellation.cancelled() {
        return Err(crate::EditingAnalysisError::Cancelled);
    }
    result.map_err(|failure| match failure {
        PhaseFailure::Cancelled(()) => crate::EditingAnalysisError::Cancelled,
        PhaseFailure::Diagnostics(diagnostics) => crate::EditingAnalysisError::Input(
            resolve_current_source_diagnostics(input, diagnostics),
        ),
    })
}

/// A driver lowering failure always has a primary error, even if warnings came first.
#[derive(Debug)]
pub struct CurrentHirFailure {
    warnings: Vec<SourceDiagnostic>,
    error: Box<SourceDiagnostic>,
    rest: std::vec::IntoIter<SourceDiagnostic>,
}

impl CurrentHirFailure {
    fn new(diagnostics: Vec<SourceDiagnostic>) -> Self {
        let mut warnings = Vec::new();
        let mut rest = diagnostics.into_iter();
        let error = loop {
            match rest.next() {
                Some(d) if d.severity == scoop_source::DiagnosticSeverity::Warning => {
                    warnings.push(d)
                }
                Some(error) => break error,
                None => {
                    break SourceDiagnostic::internal(
                        scoop_source::DiagnosticCode::ICE0501,
                        "current Cone HIR lowering failed without an error diagnostic",
                    );
                }
            }
        };
        Self {
            warnings,
            error: Box::new(error),
            rest,
        }
    }

    pub fn into_parts(self) -> (scoop_source::DiagnosticIdentifier, Vec<SourceDiagnostic>) {
        let primary = self.error.code.clone();
        let mut diagnostics = self.warnings;
        diagnostics.push(*self.error);
        diagnostics.extend(self.rest);
        (primary, diagnostics)
    }
}

/// Lowers current sources, asking the driver to fill missing interface bodies.
pub fn lower_current_cone_with_generator(
    requested: scoop_identity::RequestedConeKind,
    input: &CurrentConeSources<'_, '_>,
    generator: &mut dyn hir::MethodBodyGenerator,
) -> Result<hir::DependencyHirOutput, CurrentHirFailure> {
    lower_current_mode(requested, input, false, Some(generator)).map_err(CurrentHirFailure::new)
}

/// Builds the current Cone's tests with a generated executable entry.
pub fn lower_current_tests(
    input: &CurrentConeSources<'_, '_>,
) -> Result<hir::DependencyHirOutput, Vec<SourceDiagnostic>> {
    lower_current_mode(
        scoop_identity::RequestedConeKind::Executable,
        input,
        true,
        None,
    )
}

/// Uses the same generation step while compiling the current Cone's tests.
pub fn lower_current_tests_with_generator(
    requested: scoop_identity::RequestedConeKind,
    input: &CurrentConeSources<'_, '_>,
    generator: &mut dyn hir::MethodBodyGenerator,
) -> Result<hir::DependencyHirOutput, CurrentHirFailure> {
    lower_current_mode(requested, input, true, Some(generator)).map_err(CurrentHirFailure::new)
}

fn lower_current_mode(
    requested: scoop_identity::RequestedConeKind,
    input: &CurrentConeSources<'_, '_>,
    tests: bool,
    generator: Option<&mut dyn hir::MethodBodyGenerator>,
) -> Result<hir::DependencyHirOutput, Vec<SourceDiagnostic>> {
    with_current_source_diagnostics(input, || {
        let source = lower_current_export_inner(
            requested,
            input,
            tests,
            generator,
            None,
            &cancellation::uninterrupted,
        )
        .map_err(PhaseFailure::into_diagnostics)?;
        let sources = source
            .export
            .source_files
            .iter()
            .map(|source| source.identity.clone())
            .collect::<Vec<_>>();
        let mut output = finish_output(
            source.export,
            source.warnings,
            input.semantic_world(),
            Some(&source.imported_dependencies),
        )
        .map_err(|mut diagnostics| {
            for diagnostic in &mut diagnostics {
                diagnostic.resolve_sources(&sources);
            }
            diagnostics
        })?;
        output.documentation = source.documentation;
        hir::DependencyHirOutput::try_new(
            output,
            source.imported_dependencies,
            source.binding_witness_uses,
        )
        .map_err(|error| {
            vec![Diagnostic::at(
                scoop_source::DiagnosticCode::ICE0501,
                Span { start: 0, end: 0 },
                format!("failed to seal dependency-aware HIR: {error}"),
            )]
        })
    })
}

fn with_current_source_diagnostics<T>(
    input: &CurrentConeSources<'_, '_>,
    run: impl FnOnce() -> Result<T, Vec<Diagnostic>>,
) -> Result<T, Vec<SourceDiagnostic>> {
    run().map_err(|diagnostics| resolve_current_source_diagnostics(input, diagnostics))
}

fn resolve_current_source_diagnostics(
    input: &CurrentConeSources<'_, '_>,
    diagnostics: Vec<Diagnostic>,
) -> Vec<SourceDiagnostic> {
    let sources = input
        .sources()
        .iter()
        .map(|source| source.text().identity().clone())
        .collect::<Vec<_>>();
    bind_diagnostics(diagnostics, &sources)
}

fn lower_current_export_inner<C>(
    requested: scoop_identity::RequestedConeKind,
    input: &CurrentConeSources<'_, '_>,
    tests: bool,
    generator: Option<&mut dyn hir::MethodBodyGenerator>,
    cancellation: Option<FrontendCancellation>,
    check: &impl Fn() -> Result<(), C>,
) -> Result<hir::DependencyExportHirOutput, PhaseFailure<C>> {
    PhaseFailure::check(check)?;
    let (files, mut sources) = materialize_current_sources(input.sources());
    for source in &mut sources {
        if let Some(coordinate) = input.source_names().get(&source.identity.cone()) {
            source.name = format!("{coordinate}/{}", source.identity.logical_path().as_str());
        }
    }
    let world = input.semantic_world();
    let mut lowerer = prepare_current_lowerer(sources, world)?;
    let projected;
    let files = if requested == scoop_identity::RequestedConeKind::DynamicLibrary {
        let (boundary, declarations) = crate::dynamic_exports::project(&files, world)?;
        lowerer.dynamic_exports = Some(boundary.into());
        projected = declarations;
        projected.iter().collect()
    } else {
        files
    };
    lowerer.source_target = input.source_target;
    lowerer.cancellation = cancellation;
    lowerer.source_names = input.source_names().clone().into();
    lowerer.compile_time_inputs = input.compile_time_inputs().cloned();
    lowerer.test_dependencies = input.test_dependencies().clone();
    lowerer.documentation = input.documentation().map(|sources| {
        crate::documentation::DocumentationContext::new(sources.iter().enumerate()).into()
    });
    if tests {
        lowerer.test_compilation = Some(crate::test_entry::TestCompilation::new(world));
    }
    let lowerer = match input.core() {
        CoreProtocolInput::CurrentDeclarations => lowerer,
        CoreProtocolInput::Imported(core) => lowerer.with_imported_core(core),
    };
    let (mut module, mut warnings, completion) =
        lowerer.run_with_dependencies(&files, world, generator, check)?;
    // An inlined ordinary body would resolve its static dependencies in
    // the caller's module. Keep calls across a DSO on the provider entry.
    module.ir_template_export = if requested == scoop_identity::RequestedConeKind::DynamicLibrary {
        hir::IrTemplateExport::Off
    } else {
        input.ir_template_export()
    };
    for file in &mut module.source_files {
        if let Some(path) = input
            .sources()
            .diagnostic_context()
            .display_locator(&file.identity)
        {
            file.debug_path = path.to_string_lossy().as_ref().into();
        }
    }
    PhaseFailure::check(check)?;
    let output_kind = if tests {
        crate::test_entry::output_kind(&module)?
    } else {
        select_cone_output_kind(
            &module,
            requested,
            input.deny_unhandled_throw,
            &mut warnings,
        )?
    };
    let selected = completion.dependencies.finish();
    let sources = module
        .source_files
        .iter()
        .map(|source| source.identity.clone())
        .collect::<Vec<_>>();
    let warnings = warnings
        .into_iter()
        .map(|warning| warning.bind(&sources))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| {
            vec![Diagnostic::internal(
                scoop_source::DiagnosticCode::ICE0501,
                error,
            )]
        })?;
    let export =
        seal_export_output(module, output_kind, Some(&selected)).map_err(|mut diagnostics| {
            for diagnostic in &mut diagnostics {
                diagnostic.resolve_sources(&sources);
            }
            diagnostics
        })?;
    PhaseFailure::check(check)?;
    Ok(hir::DependencyExportHirOutput {
        export,
        imported_dependencies: selected,
        binding_witness_uses: completion.binding_witness_uses,
        warnings,
        documentation: completion.documentation,
    })
}

pub(crate) fn prepare_current_lowerer(
    sources: Vec<crate::SourceProvider>,
    world: &hir::ImportedSemanticWorld<'_>,
) -> Result<Lowerer, Vec<Diagnostic>> {
    let dependency_selection = world.dependency_selection_plan().map_err(|error| {
        vec![Diagnostic::at(
            scoop_source::DiagnosticCode::ICE0501,
            Span { start: 0, end: 0 },
            format!("failed to prepare dependency selection: {error}"),
        )]
    })?;
    Ok(Lowerer::new()
        .with_intrinsic_sources(sources, IntrinsicDeclarationPolicy::CoreOnly)
        .with_imported_dependencies(dependency_selection))
}

impl Lowerer {
    pub(crate) fn diagnostic_source_identities(&self) -> Vec<scoop_identity::SourceIdentity> {
        self.intrinsic_sources
            .iter()
            .map(|source| source.identity.clone())
            .chain(
                self.imported_source_files
                    .iter()
                    .map(|source| source.identity.clone()),
            )
            .collect()
    }

    pub(crate) fn take_source_diagnostics(&mut self) -> Vec<Diagnostic> {
        let sources = self.diagnostic_source_identities();
        let mut diagnostics = std::mem::take(&mut self.diagnostics);
        if self.editing_declarations.is_none() {
            // A blocked use is an error during recovery. The compiler reports
            // its failed declaration, while editing queries also report the use.
            diagnostics.retain(|diagnostic| diagnostic.code != scoop_source::DiagnosticCode::E2505);
        }
        for diagnostic in &mut diagnostics {
            diagnostic.resolve_sources(&sources);
        }
        diagnostics
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scoop_source::{DiagnosticCode as C, DiagnosticSeverity as S};

    #[test]
    fn lowering_failure_preserves_order_and_uses_the_first_error() {
        let warning = SourceDiagnostic::without_location(C::W0801, S::Warning, "unused");
        let errors = vec![
            warning.clone(),
            SourceDiagnostic::without_location(C::E0501, S::Error, "first"),
            SourceDiagnostic::without_location(C::E0701, S::Error, "second"),
        ];
        let (primary, diagnostics) = CurrentHirFailure::new(errors.clone()).into_parts();
        assert_eq!(primary, C::E0501);
        assert_eq!(diagnostics, errors);
        for input in [vec![], vec![warning]] {
            let (primary, diagnostics) = CurrentHirFailure::new(input).into_parts();
            assert_eq!(primary, C::ICE0501);
            assert_eq!(diagnostics.last().unwrap().code, primary);
        }
    }
}
