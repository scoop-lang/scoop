#[derive(Debug)]
pub enum LayoutProductionError {
    HirTypes(scoop_hir::CrossConeTypeSemanticsProductionError),
    MirExports(scoop_mir_lower::MirTypeBridgeExportProductionError),
    MirUses(scoop_mir_lower::MirTypeBridgeUseLoweringError),
    MirSection(scoop_mir::MirTypeBridgeSectionError),
    Shape(scoop_lir::ShapeLinkError),
    ImmortalIdentity(scoop_wire::HashError),
    Selection(scoop_lir::LayoutAbiSectionError),
    Initialization(scoop_lir_lower::StrongProductionV2ProjectionError),
    Registration(Box<scoop_lir::ConeProductionWriterError>),
    LayoutExports(scoop_lir_lower::LayoutAbiExportLoweringError),
    LayoutUses(scoop_lir_lower::LayoutAbiDependencyLoweringError),
    Wasm(scoop_codegen_wasm::Error),
    WasmArtifact(scoop_slib::WasmArtifactError),
    Codegen(scoop_codegen::CodegenError),
    Artifact(crate::LayoutArtifactProductionError),
}

impl std::fmt::Display for LayoutProductionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let source =
            std::error::Error::source(self).expect("every layout production error has a cause");
        write!(
            f,
            "cannot produce the current Cone layout artifact: {source}"
        )
    }
}

impl std::error::Error for LayoutProductionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(match self {
            Self::HirTypes(error) => error,
            Self::MirExports(error) => error,
            Self::MirUses(error) => error,
            Self::MirSection(error) => error,
            Self::Shape(error) => error,
            Self::ImmortalIdentity(error) => error,
            Self::Selection(error) => error,
            Self::Initialization(error) => error,
            Self::Registration(error) => error.as_ref(),
            Self::LayoutExports(error) => error,
            Self::LayoutUses(error) => error,
            Self::Wasm(error) => error,
            Self::WasmArtifact(error) => error,
            Self::Codegen(error) => error,
            Self::Artifact(error) => error,
        })
    }
}

impl LayoutProductionError {
    pub fn code(&self) -> scoop_source::DiagnosticCode {
        use scoop_lir::LayoutAbiSectionError as Section;
        use scoop_lir_lower::{
            LayoutAbiDependencyLoweringError as Dependency, LayoutAbiExportLoweringError as Export,
            StrongProductionV2ProjectionError as Initialization,
        };
        use scoop_source::DiagnosticCode as C;
        match self {
            Self::LayoutExports(Export::CountOverflow)
            | Self::LayoutUses(Dependency::Production(Export::CountOverflow)) => C::E2205,
            Self::ImmortalIdentity(e) if e.is_capacity_error() => C::E2205,
            Self::Selection(Section::Encoding(e))
            | Self::LayoutExports(Export::Encoding(e))
            | Self::LayoutUses(Dependency::Production(Export::Encoding(e)))
                if e.is_capacity_error() =>
            {
                C::E2205
            }
            Self::Selection(Section::Resource(e))
            | Self::Initialization(Initialization::Resource(e))
            | Self::LayoutExports(Export::Resource(e))
            | Self::LayoutUses(
                Dependency::Resource(e) | Dependency::Production(Export::Resource(e)),
            ) if e.is_allocation_error() => C::E2205,
            Self::HirTypes(_) => C::ICE0501,
            Self::MirExports(_) | Self::MirUses(_) | Self::MirSection(_) => C::ICE0701,
            Self::Shape(_)
            | Self::ImmortalIdentity(_)
            | Self::Selection(_)
            | Self::Initialization(_)
            | Self::Registration(_)
            | Self::LayoutExports(_)
            | Self::LayoutUses(_) => C::ICE1201,
            Self::Wasm(scoop_codegen_wasm::Error::SignatureLimit { .. }) => C::E2205,
            Self::Wasm(_) | Self::WasmArtifact(_) => C::ICE1201,
            Self::Codegen(e) => e.code(),
            Self::Artifact(e) => e.code(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::LayoutProductionError as Error;
    use scoop_lir_lower::LayoutAbiExportLoweringError as Export;
    use scoop_source::DiagnosticCode as C;
    use scoop_wire::{HashError, cbor::EncodeError};

    #[test]
    fn layout_capacity_and_invalid_producer_values_have_distinct_codes() {
        assert_eq!(Error::LayoutExports(Export::CountOverflow).code(), C::E2205);
        assert_eq!(
            Error::LayoutExports(Export::Encoding(EncodeError::Allocation)).code(),
            C::E2205
        );
        assert_eq!(
            Error::ImmortalIdentity(HashError::CborEncoding(EncodeError::LengthLimit)).code(),
            C::E2205
        );
        assert_eq!(
            Error::ImmortalIdentity(HashError::InvalidDomain).code(),
            C::ICE1201
        );
        assert_eq!(
            Error::LayoutExports(Export::Encoding(EncodeError::OutputSinkMismatch)).code(),
            C::ICE1201
        );
    }
}
