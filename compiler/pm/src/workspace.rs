use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
};

use scoop_identity::{ConeCoordinate, RequestedConeKind};
use scoop_manifest::package::{DependencyRequest, PackageDocument, RegistryUrl};
use scoop_manifest::{DependencyCoordinateKey, NativeConfig, SourceSelection};

use crate::{ManifestOrigin, PmError, PmResult};

mod discover;
pub(crate) use discover::project_registry;
mod expand;
mod load;
mod overlays;
mod subprojects;

pub use overlays::ManifestOverlays;

use load::LoadedManifest;

#[derive(Clone, Debug)]
pub struct ExpandedDependency {
    pub when: Option<scoop_manifest::TargetCondition>,
    pub request: DependencyRequest,
    pub origin: ManifestOrigin,
    pub inherited_at: Option<ManifestOrigin>,
    /// Relative source locators use the declaration's directory, not the member's.
    pub base: PathBuf,
    pub registry: Option<RegistryUrl>,
}

#[derive(Clone, Debug)]
pub struct ExpandedCone {
    pub coordinate: ConeCoordinate,
    pub kind: RequestedConeKind,
    pub dependencies: BTreeMap<DependencyCoordinateKey, ExpandedDependency>,
    pub test_dependencies: BTreeMap<DependencyCoordinateKey, ExpandedDependency>,
    pub build_dependencies: BTreeMap<DependencyCoordinateKey, ExpandedDependency>,
    pub sources: SourceSelection,
    pub test_sources: SourceSelection,
    pub native: NativeConfig,
    pub metadata: scoop_manifest::package::PackageMetadata,
}

#[derive(Clone, Debug)]
pub struct WorkspaceMember {
    pub owner: Option<String>,
    pub relative_path: String,
    pub directory: PathBuf,
    pub input_directory: PathBuf,
    pub manifest: PathBuf,
    pub manifest_text: String,
    pub document: Arc<PackageDocument>,
    pub cone: ExpandedCone,
}

#[derive(Debug)]
pub struct Workspace {
    pub root: PathBuf,
    pub manifest: PathBuf,
    root_manifest: Arc<LoadedManifest>,
    pub members: BTreeMap<DependencyCoordinateKey, WorkspaceMember>,
    pub document: Arc<PackageDocument>,
    defaults: Vec<DependencyCoordinateKey>,
    invoking_member: Option<DependencyCoordinateKey>,
    pub(crate) inputs: Vec<(PathBuf, crate::cache::FileStamp)>,
    pub(crate) missing_inputs: BTreeSet<PathBuf>,
    pub(crate) overlays: ManifestOverlays,
}

#[derive(Clone, Debug, Default)]
pub enum MemberSelection {
    #[default]
    Default,
    All,
    Packages(Vec<DependencyCoordinateKey>),
    Install(Option<DependencyCoordinateKey>),
}

impl Workspace {
    pub(crate) fn validate_edited_member(
        &self,
        member: &WorkspaceMember,
        text: &str,
    ) -> PmResult<()> {
        let document =
            scoop_manifest::package::parse_package_manifest(text, scoop_toolchain::SOURCE_TARGETS)
                .map_err(|error| {
                    let mut result = PmError::new(
                        error.code(),
                        format!("{}: {error}", member.manifest.display()),
                    );
                    if let Some(span) = error.span() {
                        result.origins.push(ManifestOrigin {
                            manifest: member.manifest.clone(),
                            span: span.range(),
                        });
                    }
                    result
                })?;
        let loaded = LoadedManifest {
            input_directory: member.input_directory.clone(),
            path: member.manifest.clone(),
            directory: member.directory.clone(),
            document: Arc::new(document),
            text: text.into(),
        };
        expand::expand(&loaded, self.inheritance()).map(|_| ())
    }

    fn inheritance(&self) -> Option<&LoadedManifest> {
        self.document
            .workspace
            .as_ref()
            .map(|_| self.root_manifest.as_ref())
    }

    pub fn discover(cwd: &Path, input: Option<&Path>) -> PmResult<Self> {
        Self::discover_with_overlays(cwd, input, ManifestOverlays::default())
    }

    pub fn discover_with_overlays(
        cwd: &Path,
        input: Option<&Path>,
        overlays: ManifestOverlays,
    ) -> PmResult<Self> {
        discover::discover(cwd, input, None, None, overlays)
    }

    pub(crate) fn discover_cached(
        cwd: &Path,
        input: Option<&Path>,
        cache: &crate::cache::PackageCache,
        boundary: Option<&Path>,
        overlays: ManifestOverlays,
    ) -> PmResult<Self> {
        discover::discover(cwd, input, Some(cache), boundary, overlays)
    }

    pub(crate) fn packaged(
        directory: PathBuf,
        text: String,
        document: PackageDocument,
    ) -> PmResult<WorkspaceMember> {
        let loaded = LoadedManifest {
            input_directory: directory.clone(),
            path: directory.join("Cone.toml"),
            directory,
            text,
            document: Arc::new(document),
        };
        Ok(WorkspaceMember {
            owner: None,
            input_directory: loaded.input_directory.clone(),
            relative_path: ".".into(),
            directory: loaded.directory.clone(),
            manifest: loaded.path.clone(),
            manifest_text: loaded.text.clone(),
            document: loaded.document.clone(),
            cone: expand::expand(&loaded, None)?,
        })
    }

    pub fn select(&self, selection: &MemberSelection) -> PmResult<Vec<&WorkspaceMember>> {
        let keys: BTreeSet<_> = match selection {
            MemberSelection::Install(member) => {
                let selection = member
                    .as_ref()
                    .map(|key| MemberSelection::Packages(vec![key.clone()]))
                    .unwrap_or_default();
                let mut members = self.select(&selection)?;
                members.retain(|member| member.cone.kind == RequestedConeKind::Executable);
                if members.len() != 1 {
                    return Err(PmError::new(
                        scoop_source::DiagnosticCode::E2018,
                        "install requires exactly one executable Cone; use -p group:name to select a workspace member",
                    ));
                }
                return Ok(members);
            }
            MemberSelection::All => self
                .members
                .iter()
                .filter(|(_, member)| member.owner.is_none())
                .map(|(key, _)| key.clone())
                .collect(),
            MemberSelection::Packages(keys) => keys.iter().cloned().collect(),
            MemberSelection::Default => self
                .invoking_member
                .as_ref()
                .map(|key| vec![key.clone()])
                .unwrap_or_else(|| self.defaults.clone())
                .into_iter()
                .collect(),
        };
        keys.into_iter()
            .map(|key| {
                self.members.get(&key).ok_or_else(|| {
                    PmError::new(
                        scoop_source::DiagnosticCode::E2018,
                        format!("{key} is not a member of {}", self.root.display()),
                    )
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
