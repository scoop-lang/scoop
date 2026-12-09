use super::*;
use crate::sources::registry::{FORMAT, RegistryIndex, archive};
use fs4::FileExt;
use scoop_manifest::DependencyCoordinateKey;
use std::collections::BTreeSet;

mod check;
pub use check::{check, check_target};

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    format: u32,
}

pub fn init(root: &Path) -> PmResult<()> {
    let config = root.join("config.json");
    if config.try_exists().map_err(|e| PmError::io(&config, e))? {
        return configured(root);
    }
    write_json(&config, &Config { format: FORMAT })
}

fn configured(root: &Path) -> PmResult<()> {
    let config: Config = read_json(&root.join("config.json"))?;
    if config.format != FORMAT {
        return Err(error(format!(
            "unsupported registry format {}",
            config.format
        )));
    }
    Ok(())
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> PmResult<T> {
    let file = fs::File::open(path).map_err(|e| PmError::io(path, e))?;
    serde_json::from_reader(std::io::BufReader::new(file))
        .map_err(|cause| error(format!("{}: {cause}", path.display())))
}

pub(super) fn write_json(path: &Path, value: &impl serde::Serialize) -> PmResult<()> {
    let mut bytes = serde_json::to_vec_pretty(value).map_err(|e| error(e.to_string()))?;
    bytes.push(b'\n');
    crate::cache::atomic_write(path, &bytes)
}

fn index_path(root: &Path, key: &DependencyCoordinateKey) -> PathBuf {
    root.join("packages")
        .join(key.group())
        .join(format!("{}.json", key.name()))
}

fn open_index(root: &Path, key: &DependencyCoordinateKey) -> PmResult<RegistryIndex> {
    let index: RegistryIndex = read_json(&index_path(root, key))?;
    // Local indexes use relative URLs. Publication tools do not contact this base.
    index.validate(&"http://localhost/".parse().expect("valid HTTP base"), key)?;
    Ok(index)
}

fn lock(root: &Path, key: &DependencyCoordinateKey) -> PmResult<fs::File> {
    let directory = root.join(".scoop/locks").join(key.group());
    fs::create_dir_all(&directory).map_err(|e| PmError::io(&directory, e))?;
    let path = directory.join(format!("{}.lock", key.name()));
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|e| PmError::io(&path, e))?;
    FileExt::lock(&file).map_err(|e| PmError::io(&path, e))?;
    Ok(file)
}

struct Release {
    coordinate: ConeCoordinate,
    version: RegistryVersion,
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
    let supported = document
        .cone
        .and_then(|cone| cone.supported_targets.map(|field| field.value));
    let version = version_record(&coordinate, kind, dependencies, supported, sha256, native);
    Ok(Release {
        coordinate,
        version,
        files,
    })
}

pub fn add(root: &Path, source: &Path) -> PmResult<ConeCoordinate> {
    configured(root)?;
    let stage = tempfile::tempdir().map_err(|e| PmError::io(root, e))?;
    let release = read_release(source, stage.path(), None)?;
    let key = DependencyCoordinateKey::from_coordinate(&release.coordinate);
    let _guard = lock(root, &key)?;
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
    index.versions.push(release.version);
    index
        .versions
        .sort_by_cached_key(|v| semver::Version::parse(&v.version).expect("validated version"));
    write_json(&path, &index)?;
    Ok(release.coordinate)
}

pub fn yank(root: &Path, coordinate: &ConeCoordinate, yanked: bool) -> PmResult<()> {
    configured(root)?;
    let key = DependencyCoordinateKey::from_coordinate(coordinate);
    let _guard = lock(root, &key)?;
    let mut index = open_index(root, &key)?;
    let entry = index
        .versions
        .iter_mut()
        .find(|v| v.version == coordinate.version())
        .ok_or_else(|| error(format!("version {coordinate} does not exist")))?;
    if entry.yanked != yanked {
        entry.yanked = yanked;
        write_json(&index_path(root, &key), &index)?;
    }
    Ok(())
}
