use super::*;

pub(super) fn indexes(root: &Path) -> PmResult<BTreeSet<DependencyCoordinateKey>> {
    let directory = root.join("packages");
    let groups = match fs::read_dir(&directory) {
        Ok(groups) => groups,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Default::default()),
        Err(e) => return Err(PmError::io(&directory, e)),
    };
    let mut keys = BTreeSet::new();
    for group in groups {
        let group = group.map_err(|e| PmError::io(&directory, e))?.path();
        let entries = fs::read_dir(&group).map_err(|e| PmError::io(&group, e))?;
        for entry in entries {
            let path = entry.map_err(|e| PmError::io(&group, e))?.path();
            let name = path.file_stem().and_then(|s| s.to_str());
            let group_name = group.file_name().and_then(|s| s.to_str());
            let key = group_name
                .zip(name)
                .and_then(|(g, n)| format!("{g}:{n}").parse().ok())
                .filter(|_| path.extension().is_some_and(|ext| ext == "json"))
                .ok_or_else(|| error(format!("invalid package index path {}", path.display())))?;
            keys.insert(key);
        }
    }
    Ok(keys)
}

pub fn check(root: &Path, against: &Path) -> PmResult<()> {
    check_target(root, against, None, |_, _| Ok(()))
}

pub fn check_target(
    root: &Path,
    against: &Path,
    target: Option<&str>,
    mut build: impl FnMut(&ConeCoordinate, &Path) -> PmResult<()>,
) -> PmResult<()> {
    configured(root)?;
    configured(against)?;
    let baseline = indexes(against)?;
    let candidate = indexes(root)?;
    if let Some(missing) = baseline.difference(&candidate).next() {
        return Err(error(format!("removed package index {missing}")));
    }
    for key in candidate {
        let entries = open_index(root, &key)?.versions;
        let mut old: BTreeMap<_, _> = if baseline.contains(&key) {
            open_index(against, &key)?
                .versions
                .into_iter()
                .map(|v| (v.version.clone(), v))
                .collect()
        } else {
            BTreeMap::new()
        };
        for version in entries {
            let coordinate = ConeCoordinate::new(key.group(), key.name(), &version.version)
                .map_err(|e| error(e.to_string()))?;
            if let Some(mut previous) = old.remove(&version.version) {
                previous.yanked = version.yanked;
                if previous != version {
                    return Err(error(format!("immutable version {coordinate} changed")));
                }
                for (location, sha256) in std::iter::once((&version.archive, &version.sha256))
                    .chain(
                        version
                            .native_archives
                            .values()
                            .map(|a| (&a.archive, &a.sha256)),
                    )
                {
                    // Only the relative archives are stored alongside this index.
                    if let Some(path) = relative_archive(root, location)?
                        && digest(&path)? != *sha256
                    {
                        return Err(error(format!("changed archive {}", path.display())));
                    }
                }
                continue;
            }
            let stage = tempfile::tempdir().map_err(|e| PmError::io(root, e))?;
            let source = root.join(format!("{}.tar.zst", archive_base(&coordinate)));
            let mut actual = read_release(&source, stage.path(), target)?;
            actual.version.yanked = version.yanked;
            if actual.coordinate != coordinate || actual.version != version {
                return Err(error(format!(
                    "published files do not match index for {coordinate}"
                )));
            }
            if let Some(target) = target
                && version
                    .supported_targets
                    .as_ref()
                    .is_none_or(|values| values.iter().any(|t| t == target))
            {
                build(&coordinate, &stage.path().join("source"))?;
            }
        }
        if let Some((version, _)) = old.first_key_value() {
            return Err(error(format!("removed version {key}:{version}")));
        }
    }
    Ok(())
}

pub(super) fn relative_archive(root: &Path, location: &str) -> PmResult<Option<PathBuf>> {
    if url::Url::parse(location).is_ok() {
        return Ok(None);
    }
    let root = dunce::canonicalize(root).map_err(|e| PmError::io(root, e))?;
    let base =
        url::Url::from_directory_path(&root).map_err(|_| error("invalid static directory"))?;
    let url = base.join(location).map_err(|e| error(e.to_string()))?;
    let file = url
        .to_file_path()
        .map_err(|_| error(format!("invalid local archive URL {location}")))?;
    if !file.starts_with(root) {
        return Err(error(format!(
            "archive URL outside the static directory: {location}"
        )));
    }
    Ok(Some(file))
}
