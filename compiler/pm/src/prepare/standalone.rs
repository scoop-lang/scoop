//! Resolve standalone scripts and registry tools without a surrounding workspace.
use super::*;
use crate::{
    cache::{FileStamp, PackageCache},
    catalog::{Catalog, CatalogOptions},
    lockfile::LockTransaction,
    resolve::{config, solving},
    resolver::ResolvePolicy,
};
use scoop_source::DiagnosticCode;

pub(super) enum Root<'a> {
    Script {
        source: &'a HostPathCarrier,
        dependencies: &'a [scoop_manifest::SingleFileDependency],
    },
    Registry(Key, Box<install::Selection>),
}

pub(super) fn prepare(
    request: &PrepareRequestV1,
    mut root: Root<'_>,
    cache: &PackageCache,
    progress: Option<Progress>,
) -> PmResult<(PreparedWorkspaceV1, record::Inputs)> {
    let target = scoop_toolchain::select_compilation_target(&request.target)
        .map_err(|error| PmError::new(error.code(), error.to_string()))?;
    let triple = target.canonical_triple();
    let (workspace, lock, config) = match &mut root {
        Root::Script { source, .. } => {
            let file = path(source)?;
            let lock = request
                .lockfile
                .as_ref()
                .map(path)
                .transpose()?
                .unwrap_or_else(|| {
                    let key = scoop_wire::sha256(file.as_os_str().as_encoded_bytes());
                    cache
                        .root()
                        .join("single-files")
                        .join(format!("{key}.lock"))
                });
            (request.cwd.clone(), lock, config::registry(cache)?)
        }
        Root::Registry(key, selection) => {
            let directory = cache
                .registry(&selection.registry)
                .join("install")
                .join(key.group())
                .join(key.name())
                .join(&selection.version.version);
            (
                host(&directory)?,
                directory.join("Cone.lock"),
                std::mem::take(&mut selection.config),
            )
        }
    };
    let transaction = LockTransaction::open(&lock, cache)?;
    let lockfile = transaction.path().to_owned();
    let previous = transaction
        .current()
        .resolution(".", Purpose::Production, triple);
    if matches!(root, Root::Script { .. })
        && previous
            .is_some_and(|graph| graph.root_coordinate != ConeCoordinate::reserved_single_file())
    {
        return Err(PmError::new(
            DiagnosticCode::E2111,
            format!(
                "{} already contains a manifest root for {triple}",
                lockfile.display()
            ),
        ));
    }
    if let Root::Script { source, .. } = &root
        && request.locked
        && previous.is_none()
    {
        return Err(PmError::new(
            DiagnosticCode::E2111,
            format!(
                "no locked resolution for {} / {triple}",
                path(source)?.display()
            ),
        ));
    }
    let mut policy = ResolvePolicy {
        locked: previous
            .into_iter()
            .flat_map(|graph| &graph.nodes)
            .map(|node| (Key::from_coordinate(&node.coordinate), node.clone()))
            .collect(),
        strict: request.locked,
        ..ResolvePolicy::default()
    };
    let options = CatalogOptions {
        lock_directory: lockfile.parent().expect("lock has a directory").to_owned(),
        target,
        sysroot: path(&request.sysroot)?,
        rebuild_cones: request.rebuild_cones.iter().cloned().collect(),
        system_library_root: request.system_library_root.as_ref().map(path).transpose()?,
        artifact_roots: request
            .artifact_roots
            .iter()
            .map(path)
            .collect::<PmResult<_>>()?,
        default_registry: config.registry,
        offline: request.offline,
        require_native: request.require_native,
        local_sources_only: false,
    };
    let mut catalog = Catalog::standalone(cache, &policy, options, progress.as_ref());
    let (root, script) = match root {
        Root::Script {
            source,
            dependencies,
        } => (
            catalog.single_file_root(&path(source)?, dependencies)?,
            Some((source, dependencies)),
        ),
        Root::Registry(key, selection) => (
            catalog.registry_root(&key, &selection.registry, selection.version)?,
            None,
        ),
    };
    let solution = solving::solve(root, &mut policy, &mut catalog)?;
    let mut resolution = solution.lock(".".into(), Purpose::Production, triple.into())?;
    catalog.materialize(&solution)?;
    let builds = catalog.resolve_build_dependencies(
        &solution,
        &mut resolution,
        previous,
        &mut Vec::new(),
    )?;
    if let Some((source, _)) = script
        && request.locked
        && previous != Some(&resolution)
    {
        return Err(PmError::new(
            DiagnosticCode::E2111,
            format!("lock no longer matches {}", path(source)?.display()),
        ));
    }
    let mut nodes = Vec::with_capacity(resolution.nodes.len());
    for node in &resolution.nodes {
        let cone = if node.coordinate == resolution.root_coordinate
            && let Some((source, header)) = script
        {
            PreparedConeV1::SingleFile {
                source: source.clone(),
                header: header.to_vec(),
            }
        } else {
            let candidate = &solution.packages[&Key::from_coordinate(&node.coordinate)];
            project_input(catalog.input(candidate), node, triple, false)?
        };
        nodes.push(PreparedNodeV1 {
            cone,
            dependencies: node.dependencies.clone(),
            test_dependencies: Vec::new(),
            build_dependencies: project_builds(node, &builds)?,
        });
    }
    let install = if script.is_none() {
        Some(install::entries(
            catalog.input(&solution.packages[&solution.root]),
        )?)
    } else {
        None
    };
    let coordinate = resolution.root_coordinate.clone();
    let mut observed = catalog.input_stamps().clone();
    let mut missing = catalog.missing_inputs().clone();
    if let Some((path, stamp)) = config.input {
        match stamp {
            Some(stamp) => {
                observed.insert(path, stamp);
            }
            None => {
                missing.insert(path);
            }
        }
    }
    drop(catalog);
    if !request.locked {
        let mut roots = transaction
            .current()
            .resolutions
            .iter()
            .map(|r| r.root.clone())
            .collect::<std::collections::BTreeSet<_>>();
        roots.insert(".".into());
        transaction.publish(vec![resolution], &roots)?;
    }
    observed.insert(lockfile.clone(), FileStamp::read(&lockfile)?);
    if let Some(progress) = progress {
        progress.finish();
    }
    Ok((
        PreparedWorkspaceV1 {
            version: PACKAGE_PROTOCOL_VERSION,
            workspace,
            install,
            lockfile: host(&lockfile)?,
            resolutions: vec![PreparedResolutionV1 {
                root: ".".into(),
                coordinate,
                purpose: CompilationPurpose::Production,
                target: triple.into(),
                nodes,
            }],
        },
        record::Inputs::from_paths(&observed, &missing)?,
    ))
}
