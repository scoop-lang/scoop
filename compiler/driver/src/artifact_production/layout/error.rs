use super::*;

#[derive(Debug)]
pub enum LayoutArtifactProductionError {
    Objects(Box<ObjectError>),
    Layout(Box<slib::LayoutLinkClosureError>),
    Code(Box<slib::LayoutCodeFingerprintError>),
    Assembly(Box<slib::CrossConeLayoutArtifactWriteError>),
    LinkSupport(slib::LinkSupportError),
}

impl From<ObjectError> for LayoutArtifactProductionError {
    fn from(error: ObjectError) -> Self {
        Self::Objects(Box::new(error))
    }
}

impl std::fmt::Display for LayoutArtifactProductionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Objects(error) => error.fmt(f),
            Self::Layout(error) => error.fmt(f),
            Self::Code(error) => error.fmt(f),
            Self::Assembly(error) => error.fmt(f),
            Self::LinkSupport(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for LayoutArtifactProductionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Objects(error) => Some(error.as_ref()),
            Self::Layout(error) => Some(error.as_ref()),
            Self::Code(error) => Some(error.as_ref()),
            Self::Assembly(error) => Some(error.as_ref()),
            Self::LinkSupport(error) => Some(error),
        }
    }
}

impl LayoutArtifactProductionError {
    pub fn code(&self) -> scoop_source::DiagnosticCode {
        use scoop_source::DiagnosticCode as C;
        use slib::{
            ArchiveWriteError as Archive, CrossConeLayoutArtifactWriteError as Assembly,
            LayoutCodeFingerprintError as Code, LayoutLinkClosureError as Layout,
            SlibWriteError as Write,
        };
        match self {
            Self::Objects(e) => e.code(),
            Self::Layout(error) => match error.as_ref() {
                Layout::ImportIndexOverflow => C::E2205,
                Layout::Resource(e) if e.is_allocation_error() => C::E2205,
                _ => C::ICE2401,
            },
            Self::Code(error) => match error.as_ref() {
                Code::LinkContributionEncoding(e) if e.is_capacity_error() => C::E2205,
                Code::Hash(e) if e.is_capacity_error() => C::E2205,
                _ => C::ICE2401,
            },
            Self::Assembly(error) => match error.as_ref() {
                Assembly::Encoding { source, .. }
                | Assembly::MetadataEnvelopeEncoding { source, .. }
                | Assembly::Archive(Write::ManifestEncoding(source))
                    if source.is_capacity_error() =>
                {
                    C::E2205
                }
                Assembly::Archive(Write::Archive(
                    Archive::LengthOverflow | Archive::Allocation,
                )) => C::E2205,
                _ => C::ICE2401,
            },
            Self::LinkSupport(_) => C::ICE2401,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::LayoutArtifactProductionError as Error;
    use scoop_slib::{LayoutCodeFingerprintError, LayoutLinkClosureError};
    use scoop_source::DiagnosticCode as C;
    use scoop_wire::{HashError, WireError, WireErrorKind, WirePath};

    #[test]
    fn layout_artifact_capacity_preserves_wire_and_hash_causes() {
        let resource = |kind| {
            Error::Layout(Box::new(LayoutLinkClosureError::Resource(WireError::new(
                kind,
                WirePath::root(),
                None,
            ))))
        };
        assert_eq!(resource(WireErrorKind::Allocation).code(), C::E2205);
        assert_eq!(
            resource(WireErrorKind::IntegerOutOfRange).code(),
            C::ICE2401
        );
        let hash = |cause| Error::Code(Box::new(LayoutCodeFingerprintError::Hash(cause)));
        assert_eq!(hash(HashError::LengthOverflow).code(), C::E2205);
        assert_eq!(hash(HashError::InvalidDomain).code(), C::ICE2401);
    }
}
