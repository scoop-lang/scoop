use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use scoop_manifest::DependencyCoordinateKey as Key;

use crate::{
    MemberSelection, PmError, PmResult, Workspace,
    cache::PackageCache,
    catalog::{Catalog, CatalogOptions, PackageInput},
    lockfile::{LockTransaction, LockedResolution, LockedSource, Purpose},
    resolver::{self, ResolvePolicy, Solution},
};

mod changes;
pub(crate) mod config;
pub(crate) mod solving;

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum LockMode {
    Normal,
    Fetch,
    Locked,
}

pub struct ResolveRequest {
    pub progress: Option<crate::progress::Progress>,
    pub cwd: PathBuf,
    pub input: Option<PathBuf>,
    pub members: MemberSelection,
    pub subprojects: Option<scoop_protocol::package::SubprojectSelection>,
    pub purpose: Purpose,
    pub require_native: bool,
    pub target: String,
    pub sysroot: PathBuf,
    pub rebuild_cones: std::collections::BTreeSet<Key>,
    pub system_library_root: Option<PathBuf>,
    pub artifact_roots: Vec<PathBuf>,
    pub package_cache: Option<PathBuf>,
    pub lockfile: Option<PathBuf>,
    pub lock_mode: LockMode,
    pub offline: bool,
    pub update: Option<Vec<Key>>,
    pub precise: Option<(Key, String)>,
}

#[derive(Debug)]
pub struct ResolvedRoot {
    pub resolution: LockedResolution,
    pub solution: Solution,
    pub inputs: BTreeMap<Key, PackageInput>,
    pub changes: Vec<String>,
}

#[derive(Debug)]
pub struct ResolvedWorkspace {
    pub workspace: Workspace,
    pub lockfile: PathBuf,
    pub roots: Vec<ResolvedRoot>,
    pub changed: bool,
    pub(crate) inputs: BTreeMap<PathBuf, crate::cache::FileStamp>,
    pub(crate) missing_inputs: BTreeSet<PathBuf>,
}

pub fn resolve(request: ResolveRequest) -> PmResult<ResolvedWorkspace> {
    resolve_with_sources(request, false)
}

/// Inspect current declarations against a fixed lock. Offline inspection only
/// uses source directories that have already been materialized.
pub fn inspect(mut request: ResolveRequest) -> PmResult<ResolvedWorkspace> {
    request.lock_mode = LockMode::Locked;
    let local_sources_only = request.offline;
    resolve_with_sources(request, local_sources_only)
}

pub(crate) fn resolve_with_sources(
    request: ResolveRequest,
    local_sources_only: bool,
) -> PmResult<ResolvedWorkspace> {
    resolve_with_overlays(
        request,
        local_sources_only,
        crate::workspace::ManifestOverlays::default(),
    )
}

pub(crate) fn resolve_with_overlays(
    request: ResolveRequest,
    local_sources_only: bool,
    overlays: crate::workspace::ManifestOverlays,
) -> PmResult<ResolvedWorkspace> {
    if request.lock_mode != LockMode::Normal && request.update.is_some() {
        return Err(PmError::new(
            scoop_source::DiagnosticCode::E2001,
            "update cannot be combined with --locked/--frozen",
        ));
    }
    let target = scoop_toolchain::select_target(&request.target)
        .map_err(|error| PmError::new(error.code(), error.to_string()))?;
    let target_name = target.target().contract().canonical_triple();
    let cache = PackageCache::resolve(&request.cwd, request.package_cache.as_deref())?;
    let mut workspace = Workspace::discover_cached(
        &request.cwd,
        request.input.as_deref(),
        &cache,
        None,
        overlays,
    )?;
    let lockfile = request
        .lockfile
        .as_ref()
        .map(|path| request.cwd.join(path))
        .unwrap_or_else(|| workspace.root.join("Cone.lock"));
    let transaction = LockTransaction::open(&lockfile, &cache)?;
    let locked = match request.lock_mode {
        LockMode::Normal => false,
        LockMode::Fetch => !transaction.outdated,
        LockMode::Locked => true,
    };
    let lockfile = transaction.path().to_owned();
    let source_target = scoop_toolchain::source_target(target.target().id())
        .map_err(|error| PmError::new(error.code(), error.to_string()))?;
    let selected = workspace.select_roots(
        &request.members,
        request.subprojects.as_ref(),
        Some(&source_target),
        Some(&cache),
    )?;
    if selected.is_empty() {
        return Err(PmError::new(
            scoop_source::DiagnosticCode::E2018,
            "no workspace members selected",
        ));
    }
    let config = config::registry(&cache)?;
    let mut observed = BTreeMap::new();
    let mut missing_inputs = BTreeSet::new();
    if let Some((path, stamp)) = config.input {
        match stamp {
            Some(stamp) => {
                observed.insert(path, stamp);
            }
            None => {
                missing_inputs.insert(path);
            }
        }
    }
    let options = CatalogOptions {
        lock_directory: lockfile.parent().expect("lock path has parent").to_owned(),
        target,
        sysroot: request.cwd.join(&request.sysroot),
        rebuild_cones: request.rebuild_cones,
        system_library_root: request
            .system_library_root
            .map(|root| request.cwd.join(root)),
        artifact_roots: request
            .artifact_roots
            .iter()
            .map(|path| request.cwd.join(path))
            .collect(),
        default_registry: config.registry,
        offline: request.offline,
        require_native: request.require_native,
        local_sources_only,
    };
    let mut roots = Vec::new();
    let mut catalog = Catalog::new(
        &cache,
        &workspace,
        &ResolvePolicy::default(),
        options,
        request.progress.as_ref(),
    );
    for key in selected {
        let member = &workspace.members[&key];
        let previous =
            transaction
                .current()
                .resolution(&member.relative_path, request.purpose, target_name);
        if locked && previous.is_none() {
            return Err(PmError::new(
                scoop_source::DiagnosticCode::E2111,
                format!(
                    "no locked resolution for {} / {} / {target_name}",
                    member.cone.coordinate, request.purpose
                ),
            )
            .with_help(scoop_source::DiagnosticCode::H2101, "run scoop pm resolve"));
        }
        if locked
            && let Some(retired) = previous.and_then(|graph| {
                graph.nodes.iter().find(|node| {
                    matches!(node.source, LockedSource::Sysroot { .. })
                        && !Key::from_coordinate(&node.coordinate).is_system_library()
                })
            })
        {
            return Err(PmError::new(
                scoop_source::DiagnosticCode::E2111,
                format!(
                    "{} is no longer supplied by the target sysroot",
                    retired.coordinate
                ),
            )
            .with_help(scoop_source::DiagnosticCode::H2101, "run scoop pm resolve"));
        }
        let mut policy = ResolvePolicy {
            locked: previous
                .into_iter()
                .flat_map(|graph| &graph.nodes)
                .map(|node| (Key::from_coordinate(&node.coordinate), node.clone()))
                .collect(),
            strict: locked,
            update: request.update.clone(),
            precise: request.precise.clone(),
        };
        catalog.update_policy(&policy);
        let root = catalog.root(member, request.purpose)?;
        let solution = solving::solve(root, &mut policy, &mut catalog).map_err(|mut error| {
            if locked && !error.resolution_conflicts.is_empty() {
                error = error.with_help(scoop_source::DiagnosticCode::H2101, "Cone.lock cannot satisfy the current requirements; run scoop pm resolve");
            }
            if request.offline && !error.resolution_conflicts.is_empty() {
                error = error.with_note(scoop_source::DiagnosticCode::N2101, "--offline used only local metadata and Git objects; remote versions were not checked");
            }
            error
        })?;
        let resolution = solution.lock(
            member.relative_path.clone(),
            request.purpose,
            target_name.into(),
        )?;
        if locked && previous != Some(&resolution) {
            return Err(PmError::new(
                scoop_source::DiagnosticCode::E2111,
                format!("Cone.lock no longer matches {}", member.cone.coordinate),
            )
            .with_help(
                scoop_source::DiagnosticCode::H2101,
                "run scoop pm resolve without --locked",
            ));
        }
        catalog.materialize(&solution)?;
        observed.extend(
            catalog
                .input_stamps()
                .iter()
                .map(|(path, stamp)| (path.clone(), stamp.clone())),
        );
        missing_inputs.extend(catalog.missing_inputs().iter().cloned());
        let inputs = solution
            .packages
            .iter()
            .map(|(key, candidate)| (key.clone(), catalog.input(candidate).clone()))
            .collect();
        roots.push(ResolvedRoot {
            changes: changes::describe(previous, &resolution, &solution),
            resolution,
            solution,
            inputs,
        });
    }
    for key in request.update.iter().flatten() {
        if !roots
            .iter()
            .any(|root| root.solution.packages.contains_key(key))
        {
            return Err(PmError::new(
                scoop_source::DiagnosticCode::E2114,
                format!("package {key} is not in any selected dependency graph"),
            ));
        }
    }
    for (path, stamp) in &observed {
        stamp.unchanged(path)?;
    }
    for path in &missing_inputs {
        if crate::cache::FileStamp::optional(path)?.is_some() {
            return Err(PmError::new(
                scoop_source::DiagnosticCode::E2206,
                format!(
                    "input appeared while preparing packages: {}; retry the command",
                    path.display()
                ),
            ));
        }
    }
    let changed = roots.iter().any(|root| {
        transaction.current().resolution(
            &root.resolution.root,
            root.resolution.purpose,
            target_name,
        ) != Some(&root.resolution)
    });
    scoop_process::check_interrupted()
        .map_err(|error| PmError::new(scoop_source::DiagnosticCode::E2204, error.to_string()))?;
    if !locked {
        let members = workspace.lock_roots(transaction.current());
        transaction.publish(
            roots.iter().map(|root| root.resolution.clone()).collect(),
            &members,
        )?;
    }
    observed.insert(lockfile.clone(), crate::cache::FileStamp::read(&lockfile)?);
    if let Some(progress) = request.progress {
        progress.finish();
    }
    Ok(ResolvedWorkspace {
        workspace,
        lockfile,
        roots,
        changed,
        inputs: observed,
        missing_inputs,
    })
}
