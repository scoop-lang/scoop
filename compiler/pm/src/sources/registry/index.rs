use std::collections::BTreeSet;

use scoop_manifest::ConeRelativePath;

use super::*;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Config {
    pub(crate) format: u32,
}

pub(crate) fn configured(root: &Path) -> PmResult<()> {
    let config: Config = read_required(&root.join("config.json"))?;
    if config.format != FORMAT {
        return Err(PmError::new(
            scoop_source::DiagnosticCode::E2120,
            format!("unsupported registry format {}", config.format),
        ));
    }
    Ok(())
}

pub(crate) fn index_path(root: &Path, key: &DependencyCoordinateKey) -> PathBuf {
    root.join("packages")
        .join(key.group())
        .join(format!("{}.json", key.name()))
}

pub(crate) fn open_index(root: &Path, key: &DependencyCoordinateKey) -> PmResult<RegistryIndex> {
    let index: RegistryIndex = read_required(&index_path(root, key))?;
    index.validate(&RegistryUrl::local(), key)?;
    Ok(index)
}

pub fn load_index(
    client: &RegistryClient<'_>,
    registry: &RegistryUrl,
    key: &DependencyCoordinateKey,
    offline: bool,
    refresh: bool,
) -> PmResult<RegistryIndex> {
    let cache = client.cache;
    if registry.is_local() {
        let root = cache.local_registry()?;
        configured(root)?;
        return open_index(root, key);
    }
    let directory = cache.registry(registry);
    let path = directory
        .join("index")
        .join(key.group())
        .join(format!("{}.json", key.name()));
    let _guard = cache.lock("registry-index", format!("{registry}/{key}").as_bytes())?;
    if (!refresh || offline)
        && let Some(index) = read_json::<RegistryIndex>(&path)?
    {
        return Ok(index);
    }
    if offline {
        return Err(PmError::new(
            scoop_source::DiagnosticCode::E2112,
            format!("registry index for {key} at {registry} is not cached"),
        )
        .with_help(
            scoop_source::DiagnosticCode::H2101,
            "resolve without --offline".to_string(),
        ));
    }
    if let Some(progress) = client.progress {
        progress.updating(registry.as_str());
    }
    let config_path = directory.join("config.json");
    {
        let _config_guard = cache.lock("registry-config", registry.as_str().as_bytes())?;
        let config = read_json::<Config>(&config_path)?;
        let config = match config {
            Some(config) => config,
            None => {
                let config: Config =
                    download_json(&client.http, &format!("{}config.json", registry.as_str()))?;
                if config.format != FORMAT {
                    return Err(PmError::new(
                        scoop_source::DiagnosticCode::E2120,
                        format!("unsupported registry format {}", config.format),
                    ));
                }
                write_json(&config_path, &config)?;
                config
            }
        };
        if config.format != FORMAT {
            return Err(PmError::new(
                scoop_source::DiagnosticCode::E2120,
                format!("unsupported registry format {}", config.format),
            ));
        }
    }
    let url = format!(
        "{}packages/{}/{}.json",
        registry.as_str(),
        key.group(),
        key.name()
    );
    let index: RegistryIndex = download_json(&client.http, &url)?;
    index.validate(registry, key)?;
    write_json(&path, &index)?;
    Ok(index)
}

impl RegistryIndex {
    pub fn validate(&self, registry: &RegistryUrl, key: &DependencyCoordinateKey) -> PmResult<()> {
        if self.format != FORMAT || self.group != key.group() || self.name != key.name() {
            return Err(PmError::new(
                scoop_source::DiagnosticCode::E2120,
                format!("invalid registry index identity or format for {key} at {registry}"),
            ));
        }
        let mut versions = BTreeSet::new();
        for version in &self.versions {
            let coordinate = ConeCoordinate::new(&self.group, &self.name, &version.version)
                .map_err(|error| {
                    PmError::new(scoop_source::DiagnosticCode::E2010, error.to_string())
                })?;
            if !versions.insert(&version.version) {
                return Err(PmError::new(
                    scoop_source::DiagnosticCode::E2120,
                    format!("duplicate registry version {coordinate}"),
                ));
            }
            version.validate(registry, &coordinate)?;
        }
        Ok(())
    }
}

impl RegistryVersion {
    pub fn validate(&self, registry: &RegistryUrl, coordinate: &ConeCoordinate) -> PmResult<()> {
        let invalid = |message: String| {
            PmError::new(
                scoop_source::DiagnosticCode::E2120,
                format!("{coordinate}: {message}"),
            )
        };
        if self.version != coordinate.version() {
            return Err(invalid(format!(
                "registry version mismatch: {}",
                self.version
            )));
        }
        validate_archive(registry, &self.archive, &self.sha256).map_err(&invalid)?;
        if let Some(targets) = &self.supported_targets {
            scoop_manifest::package::validate_supported_targets(
                targets,
                scoop_toolchain::SOURCE_TARGETS,
            )
            .map_err(&invalid)?;
        }
        for (target, record) in &self.native_archives {
            if !scoop_toolchain::SOURCE_TARGETS
                .iter()
                .any(|candidate| candidate.triple == target)
                || self
                    .supported_targets
                    .as_ref()
                    .is_some_and(|targets| !targets.contains(target))
            {
                return Err(invalid(format!("invalid native archive target {target}")));
            }
            validate_archive(registry, &record.archive, &record.sha256).map_err(&invalid)?;
        }
        let mut keys = BTreeSet::new();
        for dependency in &self.dependencies {
            if let Some(condition) = &dependency.when {
                condition
                    .validate(scoop_toolchain::SOURCE_TARGETS)
                    .map_err(|error| {
                        PmError::new(
                            scoop_source::DiagnosticCode::E2120,
                            format!("{coordinate} dependency {}: {error}", dependency.key),
                        )
                    })?;
            }
            if !keys.insert(&dependency.key) {
                return Err(PmError::new(
                    scoop_source::DiagnosticCode::E2120,
                    format!(
                        "duplicate registry dependency {} in {coordinate}",
                        dependency.key
                    ),
                ));
            }
            if let RegistrySource::Git {
                git,
                commit,
                subdir,
            } = &dependency.source
            {
                if git.is_empty()
                    || !matches!(commit.len(), 40 | 64)
                    || !commit
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                {
                    return Err(PmError::new(
                        scoop_source::DiagnosticCode::E2120,
                        "registry Git dependency requires repository and full commit",
                    ));
                }
                ConeRelativePath::new(subdir).map_err(|message| {
                    PmError::new(scoop_source::DiagnosticCode::E2012, message)
                })?;
            }
        }
        let core = ConeCoordinate::reserved_core();
        if *coordinate != core
            && !self.dependencies.iter().any(|dependency| {
                dependency.key == DependencyCoordinateKey::from_coordinate(&core)
                    && dependency
                        .version
                        .exact_version()
                        .is_some_and(|version| version.to_string() == core.version())
            })
        {
            return Err(PmError::new(
                scoop_source::DiagnosticCode::E2120,
                format!(
                    "registry metadata for {coordinate} is missing the exact implicit core edge"
                ),
            ));
        }
        Ok(())
    }
}

fn read_required<T: serde::de::DeserializeOwned>(path: &Path) -> PmResult<T> {
    let file = fs::File::open(path).map_err(|e| PmError::io(path, e))?;
    serde_json::from_reader(std::io::BufReader::new(file)).map_err(|e| {
        PmError::new(
            scoop_source::DiagnosticCode::E2120,
            format!("{}: {e}", path.display()),
        )
    })
}

fn download_json<T: serde::de::DeserializeOwned>(http: &ureq::Agent, url: &str) -> PmResult<T> {
    let mut response = super::http::get(http, url)?;
    serde_json::from_reader(response.body_mut().as_reader()).map_err(|error| {
        PmError::new(
            scoop_source::DiagnosticCode::E2120,
            format!("{url}: {error}"),
        )
    })
}
