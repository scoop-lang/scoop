use super::*;
use crate::sources::registry::{
    FORMAT, RegistryIndex, archive,
    discovery::{Detail, detail_path},
    index::{Config, configured, index_path, open_index},
};
use fs4::FileExt;
use scoop_manifest::DependencyCoordinateKey;
use std::collections::BTreeSet;

pub(super) mod catalog;
pub use catalog::reindex;
mod check;
pub use check::{check, check_target};

pub fn init(root: &Path) -> PmResult<()> {
    // Concurrent first-time publishers must not race to replace config.json.
    let _guard = catalog_lock(root)?;
    let config = root.join("config.json");
    if config.try_exists().map_err(|e| PmError::io(&config, e))? {
        configured(root)?;
    } else {
        write_json(&config, &Config { format: FORMAT })?;
    }
    catalog::initialize(root)
}

pub(super) fn write_json(path: &Path, value: &impl serde::Serialize) -> PmResult<()> {
    let mut bytes = serde_json::to_vec_pretty(value).map_err(|e| error(e.to_string()))?;
    bytes.push(b'\n');
    crate::cache::atomic_write(path, &bytes)
}

fn package_lock(root: &Path, key: &DependencyCoordinateKey) -> PmResult<fs::File> {
    let directory = root.join(".scoop/locks").join(key.group());
    lock(&directory.join(format!("{}.lock", key.name())))
}

fn catalog_lock(root: &Path) -> PmResult<fs::File> {
    lock(&root.join(".scoop/locks/catalog.lock"))
}

fn lock(path: &Path) -> PmResult<fs::File> {
    let directory = path.parent().expect("registry lock has a parent");
    fs::create_dir_all(directory).map_err(|e| PmError::io(directory, e))?;
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|e| PmError::io(path, e))?;
    FileExt::lock(&file).map_err(|e| PmError::io(path, e))?;
    Ok(file)
}

struct Release {
    coordinate: ConeCoordinate,
    version: RegistryVersion,
    detail: Detail,
    files: Vec<(PathBuf, String, String)>,
}

/// Validate a version's staged input files before publishing its index.
fn read_release(source: &Path, stage: &Path, build_target: Option<&str>) -> PmResult<Release> {
    let snapshot = |from: &Path, name: &str| -> PmResult<PathBuf> {
        let path = stage.join(name);
        fs::copy(from, &path).map_err(|e| PmError::io(from, e))?;
        Ok(path)
    };
    let source_file = snapshot(source, "source.tar.zst")?;
    let expanded = stage.join("source");
    let shared_files = archive::extract(&source_file, &expanded)?;
    let manifest = expanded.join("Cone.toml");
    let text = fs::read_to_string(&manifest).map_err(|e| PmError::io(&manifest, e))?;
    let (coordinate, kind, dependencies, document) = published_manifest(&text)?;
    let targets = document.native.archive_members();
    let parent = source
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(coordinate.version());
    let mut native = BTreeMap::new();
    let mut files = Vec::new();
    let base = archive_base(&coordinate);
    let sha256 = digest(&source_file)?;
    files.push((source_file, format!("{base}.tar.zst"), sha256.clone()));
    for (triple, members) in targets {
        if let Some(duplicate) = members.intersection(&shared_files).next() {
            return Err(error(format!(
                "shared archive includes {triple} native file {}",
                duplicate.display()
            )));
        }
        let name = format!("{triple}.tar.zst");
        let archive = snapshot(&parent.join(&name), &name)?;
        archive::extract_native(&archive, &stage.join(&triple), &members)?;
        if build_target == Some(triple.as_str()) {
            for name in &members {
                let destination = expanded.join(name);
                let parent = destination.parent().expect("native file has a parent");
                fs::create_dir_all(parent).map_err(|e| PmError::io(parent, e))?;
                fs::rename(stage.join(&triple).join(name), &destination)
                    .map_err(|e| PmError::io(&destination, e))?;
            }
        }
        let hash = digest(&archive)?;
        files.push((archive, format!("{base}/{name}"), hash.clone()));
        native.insert(triple, hash);
    }
    let cone = document.cone.expect("published Cone");
    let supported = cone.supported_targets.map(|field| field.value);
    let detail = catalog::detail(&coordinate, cone.metadata.values, |p| {
        shared_files.contains(p).then(|| expanded.join(p))
    })?;
    let version = version_record(&coordinate, kind, dependencies, supported, sha256, native);
    Ok(Release {
        coordinate,
        version,
        detail,
        files,
    })
}

pub fn add(root: &Path, source: &Path) -> PmResult<ConeCoordinate> {
    configured(root)?;
    let stage = tempfile::tempdir().map_err(|e| PmError::io(root, e))?;
    let release = read_release(source, stage.path(), None)?;
    publish(root, release)
}

/// The package plan has already selected and validated the manifest and files.
pub(super) fn add_package(
    root: &Path,
    coordinate: &ConeCoordinate,
    version: RegistryVersion,
    detail: Detail,
    stage: &Path,
) -> PmResult<()> {
    let mut files = vec![(
        stage.join(format!("{}.tar.zst", coordinate.version())),
        version.archive.clone(),
        version.sha256.clone(),
    )];
    for (triple, native) in &version.native_archives {
        files.push((
            stage
                .join(coordinate.version())
                .join(format!("{triple}.tar.zst")),
            native.archive.clone(),
            native.sha256.clone(),
        ));
    }
    publish(
        root,
        Release {
            coordinate: coordinate.clone(),
            version,
            detail,
            files,
        },
    )
    .map(|_| ())
}

fn publish(root: &Path, release: Release) -> PmResult<ConeCoordinate> {
    let key = DependencyCoordinateKey::from_coordinate(&release.coordinate);
    let _guard = package_lock(root, &key)?;
    let path = index_path(root, &key);
    let mut index = if path.try_exists().map_err(|e| PmError::io(&path, e))? {
        open_index(root, &key)?
    } else {
        RegistryIndex {
            format: FORMAT,
            group: key.group().into(),
            name: key.name().into(),
            versions: Vec::new(),
        }
    };
    if index
        .versions
        .iter()
        .any(|v| v.version == release.version.version)
    {
        return Err(error(format!("{} already exists", release.coordinate)));
    }
    for (file, archive, hash) in release.files {
        let destination = root.join(archive);
        if destination
            .try_exists()
            .map_err(|e| PmError::io(&destination, e))?
        {
            if digest(&destination)? != hash {
                return Err(error(format!(
                    "different archive already exists at {}",
                    destination.display()
                )));
            }
            continue;
        }
        let parent = destination.parent().expect("archive belongs to a package");
        fs::create_dir_all(parent).map_err(|e| PmError::io(parent, e))?;
        let temporary =
            tempfile::NamedTempFile::new_in(parent).map_err(|e| PmError::io(parent, e))?;
        fs::copy(&file, temporary.path()).map_err(|e| PmError::io(&file, e))?;
        temporary
            .persist_noclobber(&destination)
            .map_err(|e| PmError::io(&destination, e.error))?;
    }
    write_json(
        &root.join(detail_path(&release.coordinate)),
        &release.detail,
    )?;
    index.versions.push(release.version);
    index
        .versions
        .sort_by_cached_key(|v| semver::Version::parse(&v.version).expect("validated version"));
    catalog::update(root, &key, &index, true)?;
    Ok(release.coordinate)
}

pub fn yank(root: &Path, coordinate: &ConeCoordinate, yanked: bool) -> PmResult<()> {
    configured(root)?;
    let key = DependencyCoordinateKey::from_coordinate(coordinate);
    let _guard = package_lock(root, &key)?;
    let mut index = open_index(root, &key)?;
    let entry = index
        .versions
        .iter_mut()
        .find(|v| v.version == coordinate.version())
        .ok_or_else(|| error(format!("version {coordinate} does not exist")))?;
    let changed = entry.yanked != yanked;
    entry.yanked = yanked;
    catalog::update(root, &key, &index, changed)
}
