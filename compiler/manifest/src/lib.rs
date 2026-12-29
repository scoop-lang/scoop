//! Strict `Cone.toml` parsing and deterministic current-Cone source discovery.
//!
//! Locator paths remain request-local. Successful semantic values contain only
//! canonical Cone coordinates, requested output kind, exact dependency
//! coordinates, source identities, source text, and content digests.

/// The selected executable may escalate a possible uncaught exception.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct DiagnosticPolicy {
    #[serde(default)]
    unhandled_throw: UnhandledThrow,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum UnhandledThrow {
    #[default]
    Warning,
    Error,
}

impl DiagnosticPolicy {
    pub fn deny_unhandled_throw(self) -> bool {
        self.unhandled_throw == UnhandledThrow::Error
    }
}

mod discovery;
mod file_snapshot;
mod input;
mod native;
pub mod package;
mod receivers;
pub use receivers::{ReceiverProfile, parse_receiver_observation};
mod requirement;
mod root;
mod selection;
mod semantic;
mod serde_record;
mod single_file;
mod toml_document;
mod windows;

pub use windows::WindowsConfig;

pub use discovery::{
    DiscoveredManifestSources, DiscoveredSource, DiscoveryIoOperation, SelectedManifestSources,
    SelectedSource, SourceDiscoveryError, SourceDiscoveryErrorKind, SourceDisplayLocator,
    discover_manifest_sources, discover_manifest_sources_for_tests, select_cone_sources,
    select_format_sources, select_manifest_format_sources, select_manifest_sources,
    select_manifest_sources_for_tests,
};
pub use input::{
    CurrentConeInput, CurrentConeOperandError, CurrentConeOperandErrorKind,
    classify_current_cone_operand,
};
pub use native::{
    NativeCompileFlag, NativeConfig, NativeIncludeFlag, NativeIncludePath, NativeSourceLanguage,
    SwiftLibrary, SwiftLibraryFormat, SwiftLinkage,
};
pub use requirement::VersionRequirement;
pub use root::{
    LoadedConeManifest, LocatedConeManifest, ManifestRootError, ManifestRootErrorKind,
    ManifestRootIoOperation, ManifestRootLocator, load_cone_manifest,
};
pub use scoop_identity::RequestedConeKind;
pub use selection::{
    ConditionalSourcePath, ConeRelativePath, SourceSelection, SourceTarget, TargetCondition,
    TargetPredicate,
};
pub use semantic::{
    ConeManifestSemantic, ConeManifestSpans, DependencyCoordinateKey, DependencyLocator,
    DependencyLocatorTable, DependencyManifestSpans, HostPathLocator, ManifestDependency,
    ManifestDiagnosticSpans, ManifestParseError, ManifestParseErrorKind, ManifestSpan,
    ParsedConeManifest, TestManifestConfig, parse_cone_manifest,
};
pub use single_file::{
    SingleFileDependency, SingleFileHeaderError, SingleFileInputError, SingleFileInputErrorKind,
    SingleFileInputIoOperation, SingleFileLocator, load_single_file_source,
    parse_single_file_dependencies, select_single_file_source,
};

pub use file_snapshot::{ImmutableInputSnapshot, SnapshotFileError, SnapshotIoOperation};

#[cfg(test)]
mod test_catalog;
