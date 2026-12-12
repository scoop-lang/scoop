use std::fmt;

#[derive(Debug)]
pub struct CurrentHirDiagnostics {
    primary: scoop_source::DiagnosticIdentifier,
    set: crate::CurrentConeDiagnosticSet,
}

impl CurrentHirDiagnostics {
    pub(super) fn new(
        failure: scoop_hir_lower::CurrentHirFailure,
        warnings: Vec<scoop_ast::SourceDiagnostic>,
        parsed: &scoop_ast::CurrentConeParsedSources,
        generated: &[scoop_hir::GeneratedMethodSource],
    ) -> Self {
        let (primary, mut diagnostics) = failure.into_parts();
        diagnostics.extend(warnings);
        Self {
            primary,
            set: crate::CurrentConeDiagnosticSet::from_bound(diagnostics, parsed, generated),
        }
    }

    pub fn set(&self) -> &crate::CurrentConeDiagnosticSet {
        &self.set
    }
}

#[derive(Debug)]
pub enum CurrentConeHirStageError {
    SemanticWorld(scoop_hir::ImportedSemanticWorldBuildError),
    NominalClassifier(scoop_hir::NominalExactLeafClassifierBuildError),
    Input(scoop_hir_lower::CurrentConeSourceError),
    Lowering(CurrentHirDiagnostics),
    Diagnostics(crate::CurrentConeDiagnosticSetError),
    Foundation(scoop_hir::HirFoundationBuildError),
    ProductionSection(scoop_hir::CoreBootstrapInterfaceBuildError),
    CrossConeSection(
        Box<
            scoop_hir::CrossConeHirInterfaceProductionError<
                scoop_hir::CrossConeHirProductionAuthorityError,
            >,
        >,
    ),
}

impl fmt::Display for CurrentConeHirStageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SemanticWorld(source) => source.fmt(formatter),
            Self::NominalClassifier(source) => source.fmt(formatter),
            Self::Input(source) => source.fmt(formatter),
            Self::Lowering(diagnostics) => {
                write!(
                    formatter,
                    "current Cone HIR lowering failed with {} diagnostic(s)",
                    diagnostics.set.diagnostics().len()
                )?;
                write!(formatter, "\n{}", diagnostics.set.render_human())
            }
            Self::Diagnostics(source) => source.fmt(formatter),
            Self::Foundation(source) => source.fmt(formatter),
            Self::ProductionSection(source) => source.fmt(formatter),
            Self::CrossConeSection(source) => source.fmt(formatter),
        }
    }
}

impl std::error::Error for CurrentConeHirStageError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::SemanticWorld(source) => Some(source),
            Self::NominalClassifier(source) => Some(source),
            Self::Input(source) => Some(source),
            Self::Lowering(_) => None,
            Self::Diagnostics(source) => Some(source),
            Self::Foundation(source) => Some(source),
            Self::ProductionSection(source) => Some(source),
            Self::CrossConeSection(source) => Some(source.as_ref()),
        }
    }
}

impl CurrentConeHirStageError {
    pub fn code(&self) -> scoop_source::DiagnosticIdentifier {
        use scoop_source::DiagnosticCode as C;
        match self {
            Self::SemanticWorld(_) | Self::NominalClassifier(_) => C::ICE0501.into(),
            Self::Input(_) => C::ICE0301.into(),
            Self::Lowering(ds) => ds.primary.clone(),
            Self::Diagnostics(_) => C::ICE0401.into(),
            Self::Foundation(_) | Self::ProductionSection(_) | Self::CrossConeSection(_) => {
                C::ICE2401.into()
            }
        }
    }
}
