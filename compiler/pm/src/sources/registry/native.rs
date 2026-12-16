use super::*;

pub(crate) fn fetch_native(
    client: &RegistryClient<'_>,
    registry: &RegistryUrl,
    coordinate: &ConeCoordinate,
    target: &str,
    archive: &RegistryArchive,
    document: &PackageDocument,
    offline: bool,
) -> PmResult<PathBuf> {
    let package = Path::new(coordinate.group())
        .join(coordinate.name())
        .join(coordinate.version());
    let cache = client.cache.registry(registry);
    let parent = cache.join("native").join(&package);
    let destination = parent.join(target);
    let _guard = client.cache.lock(
        "registry-native",
        format!("{registry}/{coordinate}/{target}").as_bytes(),
    )?;
    if destination
        .try_exists()
        .map_err(|e| PmError::io(&destination, e))?
    {
        return Ok(destination);
    }
    let store = cache.join("cache").join(package);
    let compressed = store.join(format!("{target}.tar.zst"));
    let download = if compressed
        .try_exists()
        .map_err(|e| PmError::io(&compressed, e))?
    {
        None
    } else {
        if offline && !registry.is_local() {
            return Err(PmError::new(
                scoop_source::DiagnosticCode::E2112,
                format!("native archive for {coordinate} / {target} is not cached"),
            )
            .with_help(
                scoop_source::DiagnosticCode::H2102,
                "fetch without --offline",
            ));
        }
        fs::create_dir_all(&store).map_err(|e| PmError::io(&store, e))?;
        let file = tempfile::NamedTempFile::new_in(&store).map_err(|e| PmError::io(&store, e))?;
        archive::download(
            client,
            coordinate,
            Some(target),
            registry,
            &archive.archive,
            file.path(),
            &archive.sha256,
        )?;
        Some(file)
    };
    fs::create_dir_all(&parent).map_err(|e| PmError::io(&parent, e))?;
    let staged = tempfile::tempdir_in(&parent).map_err(|e| PmError::io(&parent, e))?;
    let expected = document
        .native
        .static_files(target)
        .map(|(_, path)| path.as_path().to_owned())
        .collect();
    archive::extract_native(
        download.as_ref().map_or(compressed.as_path(), |f| f.path()),
        staged.path(),
        &expected,
    )?;
    if let Some(file) = download {
        file.persist(&compressed)
            .map_err(|e| PmError::io(&compressed, e.error))?;
    }
    fs::rename(staged.path(), &destination).map_err(|e| PmError::io(&destination, e))?;
    Ok(destination)
}
