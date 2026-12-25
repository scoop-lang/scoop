use super::*;
use scoop_toolchain::SOURCE_CATALOG_KEY;

#[derive(Clone, Debug)]
pub struct CachedPackage {
    pub root: PathBuf,
    pub manifest_text: String,
    pub document: PackageDocument,
    pub metadata: RegistryVersion,
}

#[derive(Serialize, Deserialize)]
struct PackageRecord {
    metadata: RegistryVersion,
    manifest_text: String,
    #[serde(default)]
    source_catalog: String,
    document: PackageDocument,
}

struct Locations<'a> {
    cache: &'a PackageCache,
    registry: &'a RegistryUrl,
    coordinate: &'a ConeCoordinate,
    archive: PathBuf,
    record: PathBuf,
    source: PathBuf,
}

impl<'a> Locations<'a> {
    fn new(
        cache: &'a PackageCache,
        registry: &'a RegistryUrl,
        coordinate: &'a ConeCoordinate,
    ) -> Self {
        let directory = cache.registry(registry);
        let name = Path::new(coordinate.group())
            .join(coordinate.name())
            .join(coordinate.version());
        let archive = directory
            .join("cache")
            .join(&name)
            .with_file_name(format!("{}.tar.zst", coordinate.version()));
        let record = archive.with_file_name(format!("{}.json", coordinate.version()));
        Self {
            cache,
            registry,
            coordinate,
            archive,
            record,
            source: directory.join("src").join(name),
        }
    }

    fn lock(&self) -> PmResult<fs::File> {
        self.cache.lock(
            "registry-archive",
            format!("{}/{}", self.registry, self.coordinate).as_bytes(),
        )
    }

    fn read_record(&self) -> PmResult<PackageRecord> {
        read_json(&self.record)?.ok_or_else(|| {
            PmError::new(
                scoop_source::DiagnosticCode::E2101,
                format!("missing package record {}", self.record.display()),
            )
        })
    }

    fn cached(
        &self,
        guard: Option<&fs::File>,
        check: impl FnOnce(&RegistryVersion) -> PmResult<()>,
    ) -> PmResult<Option<CachedPackage>> {
        if !self
            .source
            .try_exists()
            .map_err(|error| PmError::io(&self.source, error))?
        {
            return Ok(None);
        }
        let mut record = self.read_record()?;
        // Metadata and locked lookups normally need no lock. Another process
        // may have refreshed the expansion while we waited for the archive lock.
        let _guard;
        if guard.is_none() && record.source_catalog != SOURCE_CATALOG_KEY {
            _guard = self.lock()?;
            record = self.read_record()?;
        }
        check(&record.metadata)?;
        if record.source_catalog != SOURCE_CATALOG_KEY {
            record.document = manifest::parse_document(&record.manifest_text)?;
            record.source_catalog = SOURCE_CATALOG_KEY.to_owned();
            write_json(&self.record, &record)?;
        }
        Ok(Some(CachedPackage {
            root: self.source.clone(),
            manifest_text: record.manifest_text,
            document: record.document,
            metadata: record.metadata,
        }))
    }
}

pub(crate) fn cached(
    cache: &PackageCache,
    registry: &RegistryUrl,
    coordinate: &ConeCoordinate,
    version: &RegistryVersion,
) -> PmResult<Option<CachedPackage>> {
    let locations = Locations::new(cache, registry, coordinate);
    locations.cached(None, |metadata| {
        same_publication(metadata, version, &locations.source)
    })
}

pub fn fetch_locked(
    client: &RegistryClient<'_>,
    registry: &RegistryUrl,
    coordinate: &ConeCoordinate,
    archive: &str,
    sha256: &str,
    offline: bool,
) -> PmResult<CachedPackage> {
    let cache = client.cache;
    let locations = Locations::new(cache, registry, coordinate);
    if let Some(package) = locations.cached(None, |metadata| {
        if metadata.sha256 != sha256 || metadata.archive != archive {
            return Err(immutable_error(&locations.source));
        }
        Ok(())
    })? {
        return Ok(package);
    }
    let index = load_index(
        client,
        registry,
        &DependencyCoordinateKey::from_coordinate(coordinate),
        offline,
        false,
    )?;
    let version = index
        .versions
        .iter()
        .find(|version| version.version == coordinate.version())
        .ok_or_else(|| {
            PmError::new(
                scoop_source::DiagnosticCode::E2101,
                format!("locked package {coordinate} is missing from {registry}"),
            )
        })?;
    if version.archive != archive || version.sha256 != sha256 {
        return Err(immutable_error(&locations.source));
    }
    fetch(client, registry, coordinate, version, offline)
}

pub fn fetch(
    client: &RegistryClient<'_>,
    registry: &RegistryUrl,
    coordinate: &ConeCoordinate,
    version: &RegistryVersion,
    offline: bool,
) -> PmResult<CachedPackage> {
    let cache = client.cache;
    let locations = Locations::new(cache, registry, coordinate);
    let guard = locations.lock()?;
    if let Some(package) = locations.cached(Some(&guard), |metadata| {
        same_publication(metadata, version, &locations.source)
    })? {
        return Ok(package);
    }
    let archive_parent = locations.archive.parent().expect("archive has a parent");
    let source_parent = locations.source.parent().expect("package has a parent");
    fs::create_dir_all(archive_parent).map_err(|error| PmError::io(archive_parent, error))?;
    fs::create_dir_all(source_parent).map_err(|error| PmError::io(source_parent, error))?;
    let record = read_json::<PackageRecord>(&locations.record)?;
    if let Some(record) = &record {
        same_publication(&record.metadata, version, &locations.source)?;
    }
    let existing = record.is_some()
        && locations
            .archive
            .try_exists()
            .map_err(|error| PmError::io(&locations.archive, error))?;
    let download = if existing {
        None
    } else {
        if offline && !registry.is_local() {
            return Err(PmError::new(
                scoop_source::DiagnosticCode::E2112,
                format!("archive for {coordinate} is not cached"),
            )
            .with_help(
                scoop_source::DiagnosticCode::H2102,
                "fetch without --offline".to_string(),
            ));
        }
        let file = tempfile::NamedTempFile::new_in(archive_parent)
            .map_err(|error| PmError::io(archive_parent, error))?;
        archive::download(
            client,
            coordinate,
            None,
            registry,
            &version.archive,
            file.path(),
            &version.sha256,
        )?;
        Some(file)
    };
    let staged =
        tempfile::tempdir_in(source_parent).map_err(|error| PmError::io(source_parent, error))?;
    let members = archive::extract(
        download
            .as_ref()
            .map(|file| file.path())
            .unwrap_or(&locations.archive),
        staged.path(),
    )?;
    let manifest = staged.path().join("Cone.toml");
    let text =
        fs::read_to_string(&manifest).map_err(|error| PmError::manifest_read(&manifest, error))?;
    let (actual, kind, dependencies, document) = published_manifest(&text)?;
    let mut expected = version.dependencies.clone();
    expected.sort_by(|left, right| left.key.cmp(&right.key));
    let supported = document
        .cone
        .as_ref()
        .and_then(|cone| cone.supported_targets.as_ref())
        .map(|field| &field.value);
    let native = document.native.archive_members();
    if &actual != coordinate
        || kind != version.kind
        || dependencies != expected
        || supported != version.supported_targets.as_ref()
        || !native.keys().eq(version.native_archives.keys())
        || native.values().any(|files| !files.is_disjoint(&members))
    {
        return Err(PmError::new(
            scoop_source::DiagnosticCode::E2120,
            format!("archive manifest does not match registry metadata for {coordinate}"),
        ));
    }
    if let Some(download) = download {
        download
            .persist(&locations.archive)
            .map_err(|error| PmError::io(&locations.archive, error.error))?;
    }
    let record = PackageRecord {
        metadata: version.clone(),
        manifest_text: text.clone(),
        source_catalog: SOURCE_CATALOG_KEY.to_owned(),
        document: document.clone(),
    };
    write_json(&locations.record, &record)?;
    fs::rename(staged.path(), &locations.source)
        .map_err(|error| PmError::io(&locations.source, error))?;
    Ok(CachedPackage {
        root: locations.source,
        manifest_text: text,
        document,
        metadata: version.clone(),
    })
}

fn same_publication(left: &RegistryVersion, right: &RegistryVersion, path: &Path) -> PmResult<()> {
    let mut left = left.clone();
    left.yanked = right.yanked;
    if &left != right {
        return Err(immutable_error(path));
    }
    Ok(())
}

fn immutable_error(path: &Path) -> PmError {
    PmError::new(
        scoop_source::DiagnosticCode::E2120,
        format!(
            "immutable registry version metadata changed for {}; cannot overwrite the cached package",
            path.display()
        ),
    )
}
