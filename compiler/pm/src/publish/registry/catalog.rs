//! Project the sparse index and immutable details into the browser/search directory.
use super::*;
use crate::sources::registry::discovery::{
    CATALOG, Detail, Directory, DisplayHints, Entry, Release as Listing, Summary, detail_path,
};
use scoop_manifest::package::PackageMetadata;
use serde::Deserialize;

pub(in crate::publish) fn detail(
    coordinate: &ConeCoordinate,
    mut metadata: PackageMetadata,
    file: impl FnOnce(&Path) -> Option<PathBuf>,
) -> PmResult<Detail> {
    let explicit = metadata.text.get("readme");
    let readme = explicit.map_or("README.md", String::as_str);
    let source = file(Path::new(readme));
    if explicit.is_some() && source.is_none() {
        return Err(error(format!(
            "missing published readme {readme} for {coordinate}"
        )));
    }
    if let Some(path) = source
        && !metadata.text.contains_key("long-description")
    {
        let text = fs::read_to_string(&path).map_err(|e| PmError::io(&path, e))?;
        metadata.text.insert("long-description".into(), text);
    }
    Ok(Detail {
        schema: 1,
        group: coordinate.group().into(),
        name: coordinate.name().into(),
        version: coordinate.version().into(),
        metadata,
    })
}

fn load_detail(
    root: &Path,
    key: &DependencyCoordinateKey,
    version: &RegistryVersion,
) -> PmResult<PackageMetadata> {
    let coordinate = ConeCoordinate::new(key.group(), key.name(), &version.version)
        .map_err(|e| error(e.to_string()))?;
    let path = root.join(detail_path(&coordinate));
    if let Some(detail) = crate::sources::registry::read_json::<Detail>(&path)? {
        detail.validate(&coordinate)?;
        return Ok(detail.metadata);
    }
    // Migration of an older registry only needs the shared archive once.
    let source = check::relative_archive(root, &version.archive)?.ok_or_else(|| {
        error(format!(
            "missing detail for {coordinate}: provide its shared archive locally"
        ))
    })?;
    let stage = tempfile::tempdir().map_err(|e| PmError::io(root, e))?;
    let files = archive::extract(&source, stage.path())?;
    let manifest = stage.path().join("Cone.toml");
    let text = fs::read_to_string(&manifest).map_err(|e| PmError::io(&manifest, e))?;
    let (actual, _, _, document) = published_manifest(&text)?;
    if actual != coordinate {
        return Err(error(format!(
            "expected {coordinate} in {}",
            source.display()
        )));
    }
    let metadata = document.cone.expect("published Cone").metadata.values;
    let detail = detail(&coordinate, metadata, |p| {
        files.contains(p).then(|| stage.path().join(p))
    })?;
    write_json(&path, &detail)?;
    Ok(detail.metadata)
}

fn entry(
    root: &Path,
    key: &DependencyCoordinateKey,
    index: &RegistryIndex,
    display: DisplayHints,
    mut summaries: BTreeMap<semver::Version, Summary>,
) -> PmResult<Entry> {
    let mut versions = Vec::new();
    for version in &index.versions {
        let number = version.version.parse().expect("validated registry version");
        let summary = match summaries.remove(&number) {
            Some(summary) => summary,
            None => {
                let mut metadata = load_detail(root, key, version)?;
                if metadata.categories.is_empty() {
                    metadata.categories.extend(display.display_category.clone());
                }
                Summary {
                    description: metadata
                        .text
                        .remove("description")
                        .or_else(|| display.display_description.clone()),
                    categories: metadata.categories,
                    keywords: metadata.keywords,
                }
            }
        };
        versions.push(Listing {
            version: number,
            kind: version.kind,
            yanked: version.yanked,
            supported_targets: version.supported_targets.clone(),
            summary,
        });
    }
    versions.sort_by(|a, b| b.version.cmp(&a.version));
    let mut entry = Entry {
        path: format!("packages/{}/{}.json", key.group(), key.name()),
        group: index.group.clone(),
        name: index.name.clone(),
        summary: Summary::default(),
        category: None,
        display,
        versions,
    };
    entry.summary = entry
        .recommended(None)
        .or_else(|| entry.versions.first())
        .ok_or_else(|| error(format!("empty registry index for {key}")))?
        .summary
        .clone();
    entry.category = entry
        .display
        .display_category
        .clone()
        .or_else(|| entry.summary.categories.first().cloned());
    Ok(entry)
}

#[derive(Deserialize)]
struct Previous {
    schema: u32,
    search: Option<u32>,
    packages: Vec<serde_json::Value>,
}

fn save(root: &Path, mut directory: Directory) -> PmResult<()> {
    directory.packages.sort_by(|a, b| a.path.cmp(&b.path));
    let bytes = serde_json::to_vec(&directory).map_err(|e| error(e.to_string()))?;
    crate::cache::atomic_write(&root.join(CATALOG), &bytes)
}

pub(super) fn initialize(root: &Path) -> PmResult<()> {
    let _guard = lock(&root.join(".scoop/locks/catalog.lock"))?;
    if !root
        .join(CATALOG)
        .try_exists()
        .map_err(|e| PmError::io(root, e))?
        && !root
            .join("packages")
            .try_exists()
            .map_err(|e| PmError::io(root, e))?
    {
        save(root, Directory::empty())?;
    }
    Ok(())
}

/// The sparse record becomes visible before its directory entry. A failed final
/// write can be repaired by reindexing or repeating a yank operation.
pub(super) fn update(
    root: &Path,
    key: &DependencyCoordinateKey,
    index: &RegistryIndex,
    changed: bool,
) -> PmResult<()> {
    let _guard = lock(&root.join(".scoop/locks/catalog.lock"))?;
    let previous = previous(root)?;
    if changed {
        write_json(&index_path(root, key), index)?;
    }
    let previous = match previous {
        Some(current) if current.search.is_some() => current,
        legacy => return rebuild(root, legacy),
    };
    let mut directory = Directory::empty();
    let mut display = DisplayHints::default();
    let mut summaries = BTreeMap::new();
    for value in previous.packages {
        let old: Entry =
            serde_json::from_value(value).map_err(|e| error(format!("{CATALOG}: {e}")))?;
        if old.group == key.group() && old.name == key.name() {
            display = old.display;
            summaries.extend(old.versions.into_iter().map(|v| (v.version, v.summary)));
        } else {
            directory.packages.push(old);
        }
    }
    directory
        .packages
        .push(entry(root, key, index, display, summaries)?);
    save(root, directory)
}

fn previous(root: &Path) -> PmResult<Option<Previous>> {
    let previous = crate::sources::registry::read_json::<Previous>(&root.join(CATALOG))?;
    if previous
        .as_ref()
        .is_some_and(|p| p.schema != 1 || p.search.is_some_and(|s| s != 1))
    {
        return Err(error("unrecognized packages.json format"));
    }
    Ok(previous)
}

pub fn reindex(root: &Path) -> PmResult<()> {
    configured(root)?;
    let _guard = lock(&root.join(".scoop/locks/catalog.lock"))?;
    rebuild(root, previous(root)?)
}

fn rebuild(root: &Path, previous: Option<Previous>) -> PmResult<()> {
    let mut hints = BTreeMap::new();
    if let Some(previous) = previous {
        for mut package in previous.packages {
            let path = package["path"]
                .as_str()
                .ok_or_else(|| error("missing package path in packages.json"))?
                .to_owned();
            if previous.search.is_none() {
                package["display-description"] = package["description"].take();
                package["display-category"] = package["category"].take();
            }
            let display: DisplayHints =
                serde_json::from_value(package).map_err(|e| error(format!("{CATALOG}: {e}")))?;
            hints.insert(path, display);
        }
    }
    let mut directory = Directory::empty();
    for key in check::indexes(root)? {
        let index = open_index(root, &key)?;
        let display = hints
            .remove(&format!("packages/{}/{}.json", key.group(), key.name()))
            .unwrap_or_default();
        directory
            .packages
            .push(entry(root, &key, &index, display, BTreeMap::new())?);
    }
    save(root, directory)
}
