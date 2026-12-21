//! Complete validated request with independent source and protocol inputs.

use super::*;

impl LoadedSingleConeBuildRequest {
    /// Resolves source declarations for the manifest-checked dependency graph.
    pub fn validate(
        &self,
    ) -> Result<ValidatedSingleConeBuildRequest<'_>, SingleConeDependencyValidationError> {
        self.validate_inner()
    }
}

#[derive(Debug)]
pub enum SingleConeDependencyValidationError {
    ExplicitDependencies(Box<ExplicitDependencyValidationError>),
}

impl fmt::Display for SingleConeDependencyValidationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ExplicitDependencies(source) => source.fmt(formatter),
        }
    }
}

impl std::error::Error for SingleConeDependencyValidationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::ExplicitDependencies(source) => Some(source.as_ref()),
        }
    }
}

/// Source form is independent of the current library's protocol role.
pub enum ValidatedCurrentConeInput<'input> {
    Manifest {
        manifest: &'input LoadedConeManifest,
    },
    SingleFile {
        source: &'input SingleFileLocator,
    },
}

/// Frontend roles imported once from the shared dependency metadata.
pub enum ValidatedCompilerProtocols {
    CurrentDeclarations,
    Imported(Box<scoop_hir::ImportedCoreInputs>),
}

pub struct ValidatedSingleConeBuildRequest<'input> {
    pub(super) request: &'input LoadedSingleConeBuildRequest,
    pub(super) current: ValidatedCurrentConeInput<'input>,
    pub(super) dependencies: ValidatedExplicitDependencyInputSet<'input>,
    pub(super) protocols: ValidatedCompilerProtocols,
}

impl<'input> ValidatedSingleConeBuildRequest<'input> {
    pub const fn current(&self) -> &ValidatedCurrentConeInput<'input> {
        &self.current
    }

    pub const fn protocols(&self) -> &ValidatedCompilerProtocols {
        &self.protocols
    }

    pub const fn dependencies(&self) -> &ValidatedExplicitDependencyInputSet<'input> {
        &self.dependencies
    }

    pub fn target(&self) -> &scoop_toolchain::ResolvedTargetProfile {
        self.request.target.production()
    }

    pub fn target_selection(&self) -> scoop_lir::CompilationTarget {
        self.request.target.selection()
    }

    pub const fn output(&self) -> &super::super::SingleConeOutput {
        &self.request.output
    }

    pub const fn diagnostics(&self) -> DiagnosticOutputPolicy {
        self.request.diagnostics
    }

    pub const fn optimization(&self) -> scoop_lir::OptimizationMode {
        self.request.optimization
    }

    pub const fn jobs(&self) -> std::num::NonZeroUsize {
        self.request.jobs
    }

    pub const fn optimizer(&self) -> scoop_mir::optimizer::OptimizerPolicy {
        self.request.optimizer
    }

    pub const fn debug_info(&self) -> scoop_lir::DebugInfoLevel {
        self.request.debug_info
    }

    pub const fn instrumentation(&self) -> scoop_profile::Instrumentation {
        self.request.instrumentation
    }

    pub fn profile_optimizations(&self) -> scoop_profile::ProfileOptimizations {
        self.request.profile_optimizations
    }

    pub fn profile_use(&self) -> Option<&std::path::Path> {
        self.request.profile_use.as_deref()
    }

    pub const fn profile_use_required(&self) -> bool {
        self.request.profile_use_required
    }

    pub const fn export_ir(&self) -> scoop_hir::IrTemplateExport {
        self.request.export_ir
    }

    pub const fn purpose(&self) -> CompilationPurpose {
        self.request.purpose
    }

    pub fn generators(&self) -> &scoop_toolchain::GeneratorPrograms {
        &self.request.generators
    }

    pub const fn emit(&self) -> StageDumpPolicy {
        self.request.emit
    }

    pub fn parse_current_sources(
        self,
    ) -> Result<ParsedSingleConeBuildRequest<'input>, CurrentConeSourceStageError> {
        let (sources, exports) = self.request.parse_sources()?;
        Ok(ParsedSingleConeBuildRequest {
            request: self,
            sources,
            exports,
        })
    }
}

impl LoadedSingleConeBuildRequest {
    pub(super) fn parse_sources(
        &self,
    ) -> Result<(CurrentConeParsedSources, c_exports::Expansion), CurrentConeSourceStageError> {
        let parsed = match &self.current {
            LoadedCurrentConeInput::Manifest { manifest } => {
                let parsed =
                    parse_manifest_current(manifest, self.target.selection().id(), self.purpose)?;
                if self.purpose == CompilationPurpose::Production
                    && manifest.parsed().semantic().requested_kind()
                        == scoop_identity::RequestedConeKind::DynamicLibrary
                {
                    return c_exports::expand(parsed);
                }
                parsed
            }
            LoadedCurrentConeInput::SingleFile { input, .. } => {
                parse_single_discovered_source(input)?
            }
        };
        Ok((parsed, c_exports::Expansion::default()))
    }

    pub(super) fn validate_inner(
        &self,
    ) -> Result<ValidatedSingleConeBuildRequest<'_>, SingleConeDependencyValidationError> {
        let (manifest, current_identity, single_file) = match &self.current {
            LoadedCurrentConeInput::Manifest { manifest } => {
                (Some(manifest.as_ref()), manifest.identity(), &[][..])
            }
            LoadedCurrentConeInput::SingleFile { dependencies, .. } => {
                (None, ConeIdentity::SINGLE_FILE, dependencies.as_slice())
            }
        };
        let dependencies = self
            .dependencies
            .validate_inner(
                manifest,
                current_identity,
                self.target.selection(),
                self.purpose,
                single_file,
            )
            .map_err(SingleConeDependencyValidationError::ExplicitDependencies)?;
        let protocols = if current_identity == ConeIdentity::CORE {
            ValidatedCompilerProtocols::CurrentDeclarations
        } else {
            let imported = dependencies
                .semantic()
                .import_compiler_protocols(ConeIdentity::CORE)
                .map_err(|source| {
                    SingleConeDependencyValidationError::ExplicitDependencies(Box::new(
                        ExplicitDependencyValidationError::CompilerProtocols(source),
                    ))
                })?;
            ValidatedCompilerProtocols::Imported(Box::new(imported))
        };
        let current = match &self.current {
            LoadedCurrentConeInput::Manifest { manifest } => {
                ValidatedCurrentConeInput::Manifest { manifest }
            }
            LoadedCurrentConeInput::SingleFile { source, .. } => {
                ValidatedCurrentConeInput::SingleFile { source }
            }
        };
        Ok(ValidatedSingleConeBuildRequest {
            request: self,
            current,
            dependencies,
            protocols,
        })
    }
}

impl SingleConeDependencyValidationError {
    pub fn code(&self) -> scoop_source::DiagnosticCode {
        match self {
            Self::ExplicitDependencies(e) => e.code(),
        }
    }
}
