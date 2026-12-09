//! Package declarations before workspace inheritance and dependency resolution.

use std::{collections::BTreeMap, ops::Range, path::PathBuf};

use crate::{
    ConeRelativePath, DependencyCoordinateKey, ManifestParseError, ManifestParseErrorKind,
    NativeConfig, RequestedConeKind, SourceSelection, VersionRequirement,
};

mod dependency;
pub mod format;
mod parse;
mod raw;
mod registry;
mod subprojects;
pub use subprojects::{Subproject, SubprojectRole};

pub use parse::parse_package_manifest;
pub(crate) use raw::{RawSubproject, RawTest};
pub use registry::RegistryUrl;
pub(crate) use subprojects::parse as parse_subprojects;

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ManifestValue<T> {
    pub value: T,
    pub span: Range<usize>,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum InheritableValue {
    Value(ManifestValue<String>),
    Workspace { span: Range<usize> },
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ConeDeclaration {
    pub span: Range<usize>,
    pub group: InheritableValue,
    pub name: ManifestValue<String>,
    pub version: InheritableValue,
    #[serde(with = "crate::serde_record::RequestedKind")]
    pub kind: RequestedConeKind,
    pub kind_span: Range<usize>,
    pub supported_targets: Option<ManifestValue<Vec<String>>>,
    pub metadata: ConeMetadata,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ConeMetadata {
    pub license: Option<InheritableValue>,
    pub repository: Option<InheritableValue>,
    pub description: Option<ManifestValue<String>>,
    pub readme: Option<ManifestValue<String>>,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DependencyDeclaration {
    pub when: Option<crate::TargetCondition>,
    pub value: DependencyValue,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum DependencyValue {
    Workspace { span: Range<usize> },
    Request(DependencyRequest),
}

impl DependencyDeclaration {
    pub fn span(&self) -> &Range<usize> {
        match &self.value {
            DependencyValue::Workspace { span } => span,
            DependencyValue::Request(request) => &request.span,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DependencyRequest {
    pub requirement: Option<VersionRequirement>,
    pub source: PackageSource,
    pub span: Range<usize>,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum PackageSource {
    Default,
    Path(PathBuf),
    Git(GitSource),
    Registry(RegistryUrl),
    Artifact(PathBuf),
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GitSource {
    pub repository: String,
    pub reference: GitReference,
    pub subdir: ConeRelativePath,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum GitReference {
    DefaultBranch,
    Branch(String),
    Tag(String),
    Revision(String),
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceDefinition {
    pub members: Vec<ManifestValue<ConeRelativePath>>,
    pub default_members: Option<Vec<ManifestValue<ConeRelativePath>>>,
    pub cone: BTreeMap<String, ManifestValue<String>>,
    pub dependencies: BTreeMap<DependencyCoordinateKey, DependencyRequest>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PublishConfig {
    pub include: Option<Vec<ConeRelativePath>>,
    pub exclude: Vec<ConeRelativePath>,
    pub files: Vec<PublishFile>,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PublishFile {
    pub from: PathBuf,
    pub to: ConeRelativePath,
}

/// Standalone TOML preserves the tool's value types across the JSON member protocol.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ToolMetadata {
    pub toml: String,
    pub span: Range<usize>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PackageDocument {
    pub schema_span: Range<usize>,
    pub cone: Option<ConeDeclaration>,
    pub workspace: Option<WorkspaceDefinition>,
    pub subprojects: Vec<Subproject>,
    pub registry: Option<RegistryUrl>,
    pub dependencies: BTreeMap<DependencyCoordinateKey, DependencyDeclaration>,
    pub test_dependencies: BTreeMap<DependencyCoordinateKey, DependencyDeclaration>,
    pub overrides: BTreeMap<DependencyCoordinateKey, DependencyRequest>,
    pub sources: SourceSelection,
    pub test_sources: SourceSelection,
    #[serde(default)]
    pub isolate_tests: bool,
    pub native: NativeConfig,
    #[serde(default)]
    pub receiver_profile: crate::ReceiverProfile,
    #[serde(default)]
    pub windows: crate::WindowsConfig,
    pub publish: PublishConfig,
    pub tool: BTreeMap<String, ToolMetadata>,
}

pub fn validate_supported_targets(
    targets: &[String],
    catalog: &[crate::SourceTarget<'_>],
) -> Result<(), String> {
    if targets.is_empty() {
        return Err("supported-targets must contain at least one canonical triple".into());
    }
    let mut seen = std::collections::BTreeSet::new();
    for triple in targets {
        if !catalog.iter().any(|target| target.triple == triple) {
            return Err(format!(
                "unknown canonical triple {triple:?} in supported-targets"
            ));
        }
        if !seen.insert(triple) {
            return Err(format!("duplicate triple {triple:?} in supported-targets"));
        }
    }
    Ok(())
}

pub(crate) fn parse_supported_targets(
    raw: Option<toml::Spanned<Vec<String>>>,
    catalog: &[crate::SourceTarget<'_>],
) -> Result<Option<ManifestValue<Vec<String>>>, ManifestParseError> {
    raw.map(|raw| {
        validate_supported_targets(raw.get_ref(), catalog)
            .map_err(|reason| invalid(scoop_source::DiagnosticCode::E2008, reason, raw.span()))?;
        Ok(ManifestValue {
            span: raw.span(),
            value: raw.into_inner(),
        })
    })
    .transpose()
}

fn invalid(
    code: scoop_source::DiagnosticCode,
    message: impl Into<String>,
    span: Range<usize>,
) -> ManifestParseError {
    ManifestParseError::new(
        ManifestParseErrorKind::InvalidPackage(code, message.into()),
        Some(span),
    )
}

fn path(value: &str) -> Result<PathBuf, &'static str> {
    if value.is_empty() || value.contains('\0') {
        Err("path must not be empty or contain NUL")
    } else {
        Ok(PathBuf::from(value))
    }
}

#[cfg(test)]
mod tests;
