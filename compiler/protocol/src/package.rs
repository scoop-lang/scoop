//! Same-host package preparation data, independent of package-manager implementation.

use std::collections::BTreeMap;

use scoop_identity::{ConeCoordinate, RequestedConeKind};
use scoop_manifest::{DependencyCoordinateKey, ParsedConeManifest, package::format};
use scoop_slib::ArtifactManifestSummaryV1;
use serde::{Deserialize, Serialize};

use crate::{CompilationPurpose, HostPathCarrier};

mod diagnostic;
mod members;
mod overlays;
mod summary;
mod validate;

pub use members::{PackageLockedPurposesV1, PackageMemberV1, PackageMembersV1};
pub use overlays::{ManifestOverlayV1, ManifestOverlaysV1};

pub const PACKAGE_PROTOCOL_VERSION: u32 = 19;

/// Only the human-facing driver opts into framed stderr during prepare.
pub const PREPARE_PROGRESS_ENV: &str = "SCOOP_INTERNAL_PM_PROGRESS";
pub const PREPARE_PROGRESS_PREFIX: &str = "\x1e";

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageDiagnosticV1 {
    pub version: u32,
    #[serde(with = "diagnostic")]
    pub diagnostic: crate::StructuredDiagnosticV1,
}

impl PackageDiagnosticV1 {
    pub fn validate(&self) -> Result<(), String> {
        validate::version(self.version)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrepareRequestV1 {
    pub version: u32,
    pub cwd: HostPathCarrier,
    pub input: Option<HostPathCarrier>,
    pub members: PackageMemberSelectionV1,
    pub subprojects: Option<SubprojectSelection>,
    pub purpose: CompilationPurpose,
    pub require_native: bool,
    pub target: String,
    pub sysroot: HostPathCarrier,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rebuild_cones: Vec<DependencyCoordinateKey>,
    pub system_library_root: Option<HostPathCarrier>,
    pub artifact_roots: Vec<HostPathCarrier>,
    pub package_cache: Option<HostPathCarrier>,
    pub lockfile: Option<HostPathCarrier>,
    pub locked: bool,
    pub offline: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubprojectSelection {
    pub role: scoop_manifest::package::SubprojectRole,
    pub name: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "selection", rename_all = "snake_case", deny_unknown_fields)]
pub enum PackageMemberSelectionV1 {
    InstallPath {
        member: Option<DependencyCoordinateKey>,
    },
    Install {
        key: DependencyCoordinateKey,
        version: Option<String>,
        registry: Option<scoop_manifest::package::RegistryUrl>,
    },
    SingleFile {
        dependencies: Vec<scoop_manifest::SingleFileDependency>,
    },
    Default,
    All,
    Packages {
        keys: Vec<DependencyCoordinateKey>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstallEntriesV1 {
    pub bin: Option<String>,
    pub subcommand: Option<String>,
    pub generator: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparedWorkspaceV1 {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install: Option<InstallEntriesV1>,
    pub version: u32,
    pub workspace: HostPathCarrier,
    pub lockfile: HostPathCarrier,
    pub resolutions: Vec<PreparedResolutionV1>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparedResolutionV1 {
    pub root: String,
    #[serde(with = "format::coordinate")]
    pub coordinate: ConeCoordinate,
    pub purpose: CompilationPurpose,
    pub target: String,
    pub nodes: Vec<PreparedNodeV1>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparedNodeV1 {
    pub cone: PreparedConeV1,
    #[serde(with = "format::coordinates")]
    pub dependencies: Vec<ConeCoordinate>,
    #[serde(with = "format::coordinates")]
    pub test_dependencies: Vec<ConeCoordinate>,
    /// Host executables visible only to this source Cone, keyed by generator name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub build_dependencies: BTreeMap<String, PreparedResolutionV1>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "input", rename_all = "snake_case", deny_unknown_fields)]
pub enum PreparedConeV1 {
    SingleFile {
        source: HostPathCarrier,
        header: Vec<scoop_manifest::SingleFileDependency>,
    },
    Source {
        config: Box<ExpandedConeInputV1>,
        /// Shared Git/registry input; native producers must not update its lock.
        shared_source: bool,
    },
    Prebuilt {
        artifact: HostPathCarrier,
        #[serde(with = "summary")]
        summary: Box<ArtifactManifestSummaryV1>,
    },
}

impl PreparedConeV1 {
    pub fn coordinate(&self) -> &ConeCoordinate {
        match self {
            Self::SingleFile { .. } => {
                static ROOT: std::sync::OnceLock<ConeCoordinate> = std::sync::OnceLock::new();
                ROOT.get_or_init(ConeCoordinate::reserved_single_file)
            }
            Self::Source { config, .. } => config.manifest.semantic().coordinate(),
            Self::Prebuilt { summary, .. } => summary.cone().coordinate(),
        }
    }

    pub fn kind(&self) -> RequestedConeKind {
        match self {
            Self::SingleFile { .. } => RequestedConeKind::Executable,
            Self::Source { config, .. } => config.manifest.semantic().requested_kind(),
            Self::Prebuilt { summary, .. } => match summary.cone().kind() {
                scoop_slib::ConeKind::Library => RequestedConeKind::Library,
                scoop_slib::ConeKind::Executable => RequestedConeKind::Executable,
                scoop_slib::ConeKind::NativeApp => RequestedConeKind::NativeApp,
                scoop_slib::ConeKind::DynamicLibrary => RequestedConeKind::DynamicLibrary,
            },
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExpandedConeInputV1 {
    pub input_root: HostPathCarrier,
    pub root: HostPathCarrier,
    pub manifest_path: HostPathCarrier,
    /// Original configuration text is retained solely for diagnostics.
    pub manifest_text: String,
    pub manifest: ParsedConeManifest,
    pub metadata: scoop_manifest::package::PackageMetadata,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub static_libraries: BTreeMap<String, HostPathCarrier>,
}

impl ExpandedConeInputV1 {
    pub fn into_compiler_projection(mut self) -> Self {
        self.manifest = self.manifest.into_compiler_projection();
        self.static_libraries.clear();
        self.metadata = Default::default();
        self
    }

    pub fn from_manifest(
        manifest: &scoop_manifest::LoadedConeManifest,
    ) -> Result<Self, crate::HostPathError> {
        Ok(Self {
            input_root: HostPathCarrier::from_path(manifest.input_root())?,
            root: HostPathCarrier::from_path(manifest.real_root())?,
            manifest_path: HostPathCarrier::from_path(manifest.manifest_path())?,
            manifest_text: manifest.source_text().to_owned(),
            manifest: manifest.parsed().clone().into_bound(),
            metadata: manifest.metadata().clone(),
            static_libraries: BTreeMap::new(),
        })
    }
}

#[cfg(test)]
mod tests;
