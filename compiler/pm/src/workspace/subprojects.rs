use scoop_manifest::{SourceTarget, package::Subproject};
use scoop_protocol::package::SubprojectSelection;
use scoop_source::DiagnosticCode::E2018;

use super::{load::Manifests, *};

fn relative_child(parent: &str, child: &Subproject) -> String {
    if parent == "." {
        child.path.as_str().into()
    } else {
        format!("{parent}/{}", child.path.as_str())
    }
}

impl Workspace {
    pub(super) fn insert_subproject(
        &mut self,
        parent: &str,
        entry: &Subproject,
        loaded: &LoadedManifest,
    ) -> PmResult<DependencyCoordinateKey> {
        let relative_path = relative_child(parent, entry);
        if loaded.document.workspace.is_some() {
            return Err(PmError::new(
                E2018,
                format!("subproject {relative_path} declares a nested workspace"),
            ));
        }
        let cone = expand::expand(loaded, self.inheritance())?;
        let key = DependencyCoordinateKey::from_coordinate(&cone.coordinate);
        if let Some(previous) = self.members.get(&key) {
            if previous.owner.as_deref() == Some(parent)
                && previous.relative_path == relative_path
                && previous.manifest == loaded.path
            {
                return Ok(key);
            }
            return Err(PmError::new(
                E2018,
                format!(
                    "duplicate workspace coordinate {key}: {} and {}",
                    previous.manifest.display(),
                    loaded.path.display()
                ),
            ));
        }
        self.members.insert(
            key.clone(),
            WorkspaceMember {
                owner: Some(parent.into()),
                relative_path,
                directory: loaded.directory.clone(),
                input_directory: loaded.input_directory.clone(),
                manifest: loaded.path.clone(),
                manifest_text: loaded.text.clone(),
                document: loaded.document.clone(),
                cone,
            },
        );
        Ok(key)
    }

    pub fn select_roots(
        &mut self,
        selection: &MemberSelection,
        subprojects: Option<&SubprojectSelection>,
        target: Option<&SourceTarget<'_>>,
        cache: Option<&crate::cache::PackageCache>,
    ) -> PmResult<Vec<DependencyCoordinateKey>> {
        let parents = self.select(selection)?;
        let Some(selection) = subprojects else {
            return Ok(parents
                .into_iter()
                .map(|member| DependencyCoordinateKey::from_coordinate(&member.cone.coordinate))
                .collect());
        };
        let mut entries = Vec::new();
        for parent in parents {
            for entry in &parent.document.subprojects {
                if entry.role == selection.role
                    && selection
                        .name
                        .as_ref()
                        .is_none_or(|name| name == &entry.name)
                    && target.is_none_or(|target| entry.matches(target))
                {
                    entries.push((
                        parent.relative_path.clone(),
                        parent
                            .input_directory
                            .join(entry.path.as_path())
                            .join("Cone.toml"),
                        entry.clone(),
                        ManifestOrigin {
                            manifest: parent.manifest.clone(),
                            span: entry.span.clone(),
                        },
                    ));
                }
            }
        }
        if entries.is_empty() || (selection.name.is_some() && entries.len() != 1) {
            let role = match selection.role {
                scoop_manifest::package::SubprojectRole::Example => "example",
                scoop_manifest::package::SubprojectRole::TestCone => "test Cone",
            };
            let name = selection.name.as_deref().unwrap_or("*");
            return Err(PmError::new(
                E2018,
                format!(
                    "selection {role} {name:?} matched {} projects",
                    entries.len()
                ),
            ));
        }
        let mut manifests = Manifests::new(cache.cloned(), self.overlays.clone());
        let mut keys = Vec::new();
        for (parent, path, entry, origin) in entries {
            let loaded = manifests
                .load(&path)
                .map_err(|error| error.at(origin.clone()))?;
            keys.push(
                self.insert_subproject(&parent, &entry, &loaded)
                    .map_err(|error| error.at(origin))?,
            );
        }
        self.inputs.extend(manifests.inputs);
        self.missing_inputs.extend(manifests.missing_inputs);
        Ok(keys)
    }

    /// Retain nested lock records below unopened registrations without reading their manifests.
    pub(crate) fn lock_roots(&self, existing: &crate::lockfile::Lockfile) -> BTreeSet<String> {
        let mut roots: BTreeSet<_> = self
            .members
            .values()
            .map(|member| member.relative_path.clone())
            .collect();
        let unopened: BTreeSet<_> = self
            .members
            .values()
            .flat_map(|member| {
                member
                    .document
                    .subprojects
                    .iter()
                    .map(|entry| relative_child(&member.relative_path, entry))
            })
            .filter(|path| !roots.contains(path))
            .collect();
        for record in &existing.resolutions {
            if Path::new(&record.root)
                .ancestors()
                .filter_map(Path::to_str)
                .any(|path| unopened.contains(path))
            {
                roots.insert(record.root.clone());
            }
        }
        roots
    }
}
