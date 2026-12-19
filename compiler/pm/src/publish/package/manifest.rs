use super::*;
use crate::{
    ExpandedDependency,
    lockfile::{LockedSource, Lockfile},
    resolver::reference_key,
    sources::git,
};
use scoop_manifest::{
    DependencyCoordinateKey as Key,
    package::{PackageSource, RegistryUrl},
};
use toml::{Table, Value};

pub(super) fn standalone(
    member: &WorkspaceMember,
    cache: &PackageCache,
    lock: Option<&Lockfile>,
    path_registry: &PathRegistry,
    offline: bool,
) -> PmResult<Table> {
    let mut table: Table = toml::from_str(&member.manifest_text)
        .map_err(|e| error(format!("{}: {e}", member.manifest.display())))?;
    for field in ["workspace", "overrides", "registry", "publish"] {
        table.remove(field);
    }
    let cone = table
        .get_mut("cone")
        .and_then(Value::as_table_mut)
        .expect("selected Cone has a manifest");
    let coordinate = &member.cone.coordinate;
    cone.insert("group".into(), Value::from(coordinate.group()));
    cone.insert("version".into(), Value::from(coordinate.version()));
    cone.extend(Table::try_from(&member.cone.metadata).map_err(|e| error(e.to_string()))?);
    for (field, deps) in [
        ("dependencies", &member.cone.dependencies),
        ("test-dependencies", &member.cone.test_dependencies),
        ("build-dependencies", &member.cone.build_dependencies),
    ] {
        if deps.is_empty() {
            table.remove(field);
            continue;
        }
        let mut entries = Table::new();
        for (key, dep) in deps {
            let entry = dependency(key, dep, cache, lock, path_registry, offline)
                .map_err(|e| e.at(dep.origin.clone()))?;
            entries.insert(key.to_string(), Value::Table(entry));
        }
        table.insert(field.into(), Value::Table(entries));
    }
    Ok(table)
}

fn dependency(
    key: &Key,
    dep: &ExpandedDependency,
    cache: &PackageCache,
    lock: Option<&Lockfile>,
    path_registry: &PathRegistry,
    offline: bool,
) -> PmResult<Table> {
    let mut entry = Table::new();
    let mut version = dep.request.requirement.as_ref().map(ToString::to_string);
    match &dep.request.source {
        PackageSource::Default => {}
        PackageSource::Path(_) => {
            let registry = match path_registry {
                PathRegistry::Inherit(default) => dep.registry.as_ref().unwrap_or(default),
                PathRegistry::Local => &RegistryUrl::local(),
            };
            entry.insert("registry".into(), Value::from(registry.to_string()));
        }
        PackageSource::Registry(registry) => {
            entry.insert("registry".into(), Value::from(registry.to_string()));
        }
        PackageSource::Artifact(_) => {
            return Err(error(format!("cannot publish artifact dependency {key}")));
        }
        PackageSource::Git(source) => {
            let repo = git::repository_url(&source.repository, &dep.base)?;
            if repo.starts_with("file:") || Path::new(&repo).is_absolute() {
                return Err(error(format!(
                    "publishing {key} requires a portable Git repository URL"
                )));
            }
            let selector = reference_key(&source.reference);
            let commits: std::collections::BTreeSet<_> = lock
                .into_iter()
                .flat_map(|lock| &lock.resolutions)
                .flat_map(|resolution| resolution.all_nodes())
                .filter(|node| Key::from_coordinate(&node.coordinate) == *key)
                .filter_map(|node| match &node.source {
                    LockedSource::Git {
                        git,
                        commit,
                        subdir,
                        references,
                    } if *git == repo
                        && subdir == source.subdir.as_str()
                        && references.contains(&selector) =>
                    {
                        Some(commit.as_str())
                    }
                    _ => None,
                })
                .collect();
            let pinned = if commits.len() == 1 {
                commits.first().copied()
            } else {
                None
            };
            let checkout = git::checkout(cache, source, &dep.base, pinned, offline)?;
            let path = checkout.root.join(source.subdir.as_path());
            let dir = fs::canonicalize(&path).map_err(|e| PmError::io(&path, e))?;
            let workspace = Workspace::discover_cached(
                &dir,
                Some(&dir),
                cache,
                Some(&checkout.root),
                Default::default(),
            )?;
            let selected = workspace
                .members
                .get(key)
                .filter(|m| m.directory == dir)
                .ok_or_else(|| {
                    error(format!(
                        "Git dependency {key} does not select the declared Cone in {}",
                        source.subdir.as_str()
                    ))
                })?;
            let exact = selected.cone.coordinate.version();
            if let Some(requirement) = &dep.request.requirement
                && !requirement.matches(&semver::Version::parse(exact).expect("validated version"))
            {
                return Err(error(format!(
                    "Git dependency {key}:{exact} does not satisfy {requirement}"
                )));
            }
            version.get_or_insert_with(|| format!("={exact}"));
            entry.insert("git".into(), Value::from(checkout.repository));
            entry.insert("rev".into(), Value::from(checkout.commit));
            if source.subdir.as_str() != "." {
                entry.insert("subdir".into(), Value::from(source.subdir.as_str()));
            }
        }
    }
    let version =
        version.ok_or_else(|| error(format!("publishing {key} requires a version requirement")))?;
    entry.insert("version".into(), Value::from(version));
    if let Some(when) = &dep.when {
        entry.insert(
            "when".into(),
            Value::try_from(when).map_err(|e| error(e.to_string()))?,
        );
    }
    Ok(entry)
}
