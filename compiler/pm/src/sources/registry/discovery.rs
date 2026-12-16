//! Static discovery records shared by the publisher and search client.
use super::*;
use scoop_manifest::package::PackageMetadata;
use semver::Version;
use std::collections::BTreeSet;

mod cache;
pub use cache::{Mode, Reader, State};

pub fn registry(cwd: &Path, cache: &PackageCache) -> PmResult<RegistryUrl> {
    if let Some(project) = crate::workspace::project_registry(cwd)? {
        return Ok(project);
    }
    Ok(crate::resolve::config::registry(cache)?
        .registry
        .unwrap_or_default())
}

pub const CATALOG: &str = "packages.json";

#[derive(Serialize, Deserialize)]
pub struct Directory {
    pub schema: u32,
    pub search: u32,
    pub packages: Vec<Entry>,
}

#[derive(Serialize, Deserialize)]
pub struct Entry {
    pub path: String,
    pub group: String,
    pub name: String,
    #[serde(flatten)]
    pub summary: Summary,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(flatten)]
    pub display: DisplayHints,
    pub versions: Vec<Release>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct DisplayHints {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Summary {
    pub description: Option<String>,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub keywords: Vec<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Release {
    pub version: Version,
    #[serde(with = "scoop_manifest::package::format::Kind")]
    pub kind: RequestedConeKind,
    pub yanked: bool,
    pub supported_targets: Option<Vec<String>>,
    #[serde(flatten)]
    pub summary: Summary,
}

#[derive(Serialize, Deserialize)]
pub struct Detail {
    pub schema: u32,
    pub group: String,
    pub name: String,
    pub version: String,
    pub metadata: PackageMetadata,
}

pub fn detail_path(coordinate: &ConeCoordinate) -> String {
    format!(
        "metadata/{}/{}/{}.json",
        coordinate.group(),
        coordinate.name(),
        coordinate.version()
    )
}

impl Detail {
    pub fn validate(&self, coordinate: &ConeCoordinate) -> PmResult<()> {
        if self.schema != 1
            || self.group != coordinate.group()
            || self.name != coordinate.name()
            || self.version != coordinate.version()
        {
            return Err(invalid(format!(
                "invalid package metadata identity for {coordinate}"
            )));
        }
        Ok(())
    }
}

impl Release {
    pub fn available(&self, target: Option<&str>) -> bool {
        !self.yanked
            && target.is_none_or(|t| {
                self.supported_targets
                    .as_ref()
                    .is_none_or(|targets| targets.iter().any(|s| s == t))
            })
    }
}

impl Entry {
    pub fn recommended(&self, target: Option<&str>) -> Option<&Release> {
        self.versions
            .iter()
            .filter(|v| v.available(target))
            .max_by_key(|v| (v.version.pre.is_empty(), &v.version))
    }
}

fn invalid(message: String) -> PmError {
    PmError::new(scoop_source::DiagnosticCode::E2120, message)
}

impl Directory {
    pub fn empty() -> Self {
        Self {
            schema: 1,
            search: 1,
            packages: Vec::new(),
        }
    }

    pub fn validate(&self) -> PmResult<()> {
        if self.schema != 1 || self.search != 1 {
            return Err(invalid("unsupported packages.json search format".into()));
        }
        let mut paths = BTreeSet::new();
        for entry in &self.packages {
            let path = format!("packages/{}/{}.json", entry.group, entry.name);
            if path != entry.path || !paths.insert(path) || entry.versions.is_empty() {
                return Err(invalid(format!(
                    "invalid or duplicate package entry {}",
                    entry.path
                )));
            }
            let mut versions = BTreeSet::new();
            for release in &entry.versions {
                ConeCoordinate::new(&entry.group, &entry.name, &release.version.to_string())
                    .map_err(|e| invalid(e.to_string()))?;
                if !versions.insert(&release.version) {
                    return Err(invalid(format!(
                        "duplicate version {} in {}",
                        release.version, entry.path
                    )));
                }
                if let Some(targets) = &release.supported_targets {
                    scoop_manifest::package::validate_supported_targets(
                        targets,
                        scoop_toolchain::SOURCE_TARGETS,
                    )
                    .map_err(invalid)?;
                }
            }
        }
        Ok(())
    }
}
