use super::{load::Manifests, *};

pub(super) fn discover(
    cwd: &Path,
    input: Option<&Path>,
    cache: Option<&crate::cache::PackageCache>,
    boundary: Option<&Path>,
    overlays: ManifestOverlays,
) -> PmResult<Workspace> {
    let mut manifests = Manifests::new(cache.cloned(), overlays.clone());
    let input = input_manifest(cwd, input, &mut manifests)?;
    let selected = manifests.load(&input)?;
    let mut chain = Vec::new();
    let owner = find_owner(&selected, &mut manifests, boundary, &mut chain)?;
    let definition = owner.document.workspace.as_ref();
    let mut paths = Vec::new();
    if owner.document.cone.is_some() {
        paths.push((".".to_owned(), owner.clone()));
    }
    if let Some(definition) = definition {
        for member in &definition.members {
            let path = owner
                .input_directory
                .join(member.value.as_path())
                .join("Cone.toml");
            let loaded = manifests.load(&path)?;
            if loaded.document.workspace.is_some() {
                return Err(PmError::new(
                    scoop_source::DiagnosticCode::E2018,
                    "a nested workspace cannot be an outer workspace member",
                )
                .at(owner.origin(member.span.clone())));
            }
            if paths
                .iter()
                .any(|(_, existing)| existing.path == loaded.path)
            {
                return Err(PmError::new(
                    scoop_source::DiagnosticCode::E2018,
                    "duplicate workspace member",
                )
                .at(owner.origin(member.span.clone())));
            }
            paths.push((member.value.as_str().to_owned(), loaded));
        }
    }
    let mut members: BTreeMap<DependencyCoordinateKey, WorkspaceMember> = BTreeMap::new();
    let mut invoking_member = None;
    for (relative_path, loaded) in paths {
        let cone = expand::expand(&loaded, definition.map(|_| owner.as_ref()))?;
        let key = DependencyCoordinateKey::from_coordinate(&cone.coordinate);
        if let Some(previous) = members.get(&key) {
            return Err(PmError::new(
                scoop_source::DiagnosticCode::E2018,
                format!(
                    "duplicate workspace coordinate {key}: {} and {}",
                    previous.manifest.display(),
                    loaded.path.display()
                ),
            ));
        }
        if selected.path != owner.path && selected.path == loaded.path {
            invoking_member = Some(key.clone());
        }
        members.insert(
            key,
            WorkspaceMember {
                owner: None,
                input_directory: loaded.input_directory.clone(),
                relative_path,
                directory: loaded.directory.clone(),
                manifest: loaded.path.clone(),
                manifest_text: loaded.text.clone(),
                document: loaded.document.clone(),
                cone,
            },
        );
    }
    let defaults = if let Some(paths) =
        definition.and_then(|definition| definition.default_members.as_ref())
    {
        let mut defaults = BTreeSet::new();
        for path in paths {
            let key = members
                .iter()
                .find(|(_, member)| member.relative_path == path.value.as_str())
                .map(|(key, _)| key.clone())
                .ok_or_else(|| {
                    PmError::new(
                        scoop_source::DiagnosticCode::E2018,
                        format!(
                            "default member {:?} is not a workspace member",
                            path.value.as_str()
                        ),
                    )
                    .at(owner.origin(path.span.clone()))
                })?;
            if !defaults.insert(key) {
                return Err(PmError::new(
                    scoop_source::DiagnosticCode::E2018,
                    "duplicate default workspace member",
                )
                .at(owner.origin(path.span.clone())));
            }
        }
        defaults.into_iter().collect()
    } else if owner.document.cone.is_some() {
        members
            .iter()
            .filter(|(_, member)| member.relative_path == ".")
            .map(|(key, _)| key.clone())
            .collect()
    } else {
        members.keys().cloned().collect()
    };
    let mut workspace = Workspace {
        root: owner.directory.clone(),
        manifest: owner.path.clone(),
        root_manifest: owner.clone(),
        document: owner.document.clone(),
        members,
        defaults,
        invoking_member,
        inputs: manifests.inputs,
        missing_inputs: manifests.missing_inputs,
        overlays,
    };
    for (parent, entry, child) in chain.into_iter().rev() {
        let parent = workspace
            .members
            .values()
            .find(|member| member.manifest == parent.path)
            .expect("registered parent was loaded first")
            .relative_path
            .clone();
        workspace.invoking_member = Some(workspace.insert_subproject(&parent, &entry, &child)?);
    }
    Ok(workspace)
}

type Registration = (
    Arc<LoadedManifest>,
    scoop_manifest::package::Subproject,
    Arc<LoadedManifest>,
);

fn find_owner(
    selected: &Arc<LoadedManifest>,
    manifests: &mut Manifests,
    boundary: Option<&Path>,
    chain: &mut Vec<Registration>,
) -> PmResult<Arc<LoadedManifest>> {
    if selected.document.workspace.is_some() {
        return Ok(selected.clone());
    }
    for directory in selected.directory.ancestors().skip(1) {
        if boundary.is_some_and(|boundary| !directory.starts_with(boundary)) {
            break;
        }
        let path = directory.join("Cone.toml");
        if !manifests.exists(&path)? {
            continue;
        }
        let parent = manifests.load(&path)?;
        if let Some(entry) = parent.document.subprojects.iter().find(|entry| {
            parent.directory.join(entry.path.as_path()) == selected.directory
                || parent.input_directory.join(entry.path.as_path()) == selected.input_directory
        }) {
            chain.push((parent.clone(), entry.clone(), selected.clone()));
            return find_owner(&parent, manifests, boundary, chain);
        }
        if let Some(workspace) = &parent.document.workspace {
            for member in &workspace.members {
                let path = parent
                    .directory
                    .join(member.value.as_path())
                    .join("Cone.toml");
                // An unrelated, unlisted Cone does not validate other workspace members.
                let member_path = match manifests.canonicalize(&path) {
                    Ok(path) => path,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        manifests.missing_inputs.insert(path);
                        continue;
                    }
                    Err(error) => return Err(PmError::io(&path, error)),
                };
                if member_path == selected.path {
                    return Ok(parent.clone());
                }
            }
            break;
        }
    }
    Ok(selected.clone())
}

pub(crate) fn project_registry(cwd: &Path) -> PmResult<Option<RegistryUrl>> {
    let mut manifests = Manifests::new(None, ManifestOverlays::default());
    for directory in cwd.ancestors() {
        let path = directory.join("Cone.toml");
        if manifests.exists(&path)? {
            let selected = manifests.load(&path)?;
            if let Some(registry) = &selected.document.registry {
                return Ok(Some(registry.clone()));
            }
            let owner = find_owner(&selected, &mut manifests, None, &mut Vec::new())?;
            return Ok(owner.document.registry.clone());
        }
    }
    Ok(None)
}

fn input_manifest(
    cwd: &Path,
    input: Option<&Path>,
    manifests: &mut Manifests,
) -> PmResult<PathBuf> {
    if let Some(input) = input {
        let path = if input.is_absolute() {
            input.to_path_buf()
        } else {
            cwd.join(input)
        };
        if manifests.overlay_exists(&path) {
            return Ok(path);
        }
        let metadata = std::fs::metadata(&path).map_err(|error| PmError::io(&path, error))?;
        return if metadata.is_dir() {
            Ok(path.join("Cone.toml"))
        } else if metadata.is_file() && path.file_name().is_some_and(|name| name == "Cone.toml") {
            Ok(path)
        } else {
            Err(PmError::new(
                scoop_source::DiagnosticCode::E2002,
                "input must be a Cone directory or Cone.toml",
            ))
        };
    }
    for directory in cwd.ancestors() {
        let path = directory.join("Cone.toml");
        if manifests.exists(&path)? {
            return Ok(path);
        }
    }
    Err(PmError::new(
        scoop_source::DiagnosticCode::E2002,
        format!("no Cone.toml found from {} or its parents", cwd.display()),
    ))
}
