//! Project the selected portable graph onto local, fully bound compiler inputs.

use std::path::Path;

use scoop_identity::{ConeCoordinate, RequestedConeKind};
use scoop_manifest::{DependencyCoordinateKey as Key, ParsedConeManifest};
use scoop_protocol::{
    CompilationPurpose, HostPathCarrier,
    package::{
        ExpandedConeInputV1, PACKAGE_PROTOCOL_VERSION, PackageMemberSelectionV1, PrepareRequestV1,
        PreparedConeV1, PreparedNodeV1, PreparedResolutionV1, PreparedWorkspaceV1,
    },
};

use crate::{
    MemberSelection, PmError, PmResult,
    catalog::PackageInput,
    lockfile::Purpose,
    progress::Progress,
    resolve::{LockMode, ResolveRequest, ResolvedRoot, ResolvedWorkspace},
};

pub(crate) mod install;
mod record;
mod standalone;

pub fn prepare(
    request: PrepareRequestV1,
    progress: Option<Progress>,
) -> PmResult<PreparedWorkspaceV1> {
    prepare_with_sources(request, false, progress)
}

pub fn metadata(mut request: PrepareRequestV1) -> PmResult<PreparedWorkspaceV1> {
    request.locked = true;
    request.require_native = false;
    let local_sources_only = request.offline;
    prepare_with_sources(request, local_sources_only, None)
}

/// Inspect unsaved local declarations without publishing their project model.
pub fn metadata_with_overlays(
    mut request: PrepareRequestV1,
    overlays: crate::ManifestOverlays,
) -> PmResult<PreparedWorkspaceV1> {
    request.locked = true;
    request.require_native = false;
    request.offline = true;
    if overlays.is_empty() {
        return metadata(request);
    }
    request
        .validate()
        .map_err(|message| PmError::new(scoop_source::DiagnosticCode::E2502, message))?;
    let cwd = path(&request.cwd)?;
    let explicit_cache = request.package_cache.as_ref().map(path).transpose()?;
    let cache = crate::cache::PackageCache::resolve(&cwd, explicit_cache.as_deref())?;
    let request = resolve_request(request, &cache)?;
    project(crate::resolve::resolve_with_overlays(
        request, true, overlays,
    )?)
}

fn prepare_with_sources(
    request: PrepareRequestV1,
    local_sources_only: bool,
    progress: Option<Progress>,
) -> PmResult<PreparedWorkspaceV1> {
    request
        .validate()
        .map_err(|message| PmError::new(scoop_source::DiagnosticCode::E2502, message))?;
    let cwd = path(&request.cwd)?;
    let explicit_cache = request.package_cache.as_ref().map(path).transpose()?;
    let cache = crate::cache::PackageCache::resolve(&cwd, explicit_cache.as_deref())?;
    let mut request = request;
    // A new install must observe new and withdrawn versions before reusing a graph.
    let registry_root = if let PackageMemberSelectionV1::Install {
        key,
        version,
        registry,
    } = &mut request.members
    {
        let selected = install::select(
            key,
            version.as_deref(),
            registry.clone(),
            &cache,
            &request.target,
            request.offline,
            progress.as_ref(),
        )?;
        *version = Some(selected.version.version.clone());
        *registry = Some(selected.registry.clone());
        Some(standalone::Root::Registry(key.clone(), Box::new(selected)))
    } else {
        None
    };
    let record = record::PreparedRecord::new(&cache, &request, local_sources_only)?;
    let _guard = cache.lock("prepared", record.key())?;
    if let Some(prepared) = record.load()? {
        return Ok(prepared);
    }
    if !request.require_native {
        // A prepared build also contains the complete frontend model.
        let mut build = request.clone();
        build.require_native = true;
        let record = record::PreparedRecord::new(&cache, &build, false)?;
        let _build_guard = cache.lock("prepared", record.key())?;
        if let Some(mut prepared) = record.load()? {
            for resolution in &mut prepared.resolutions {
                for node in &mut resolution.nodes {
                    if let PreparedConeV1::Source { config, .. } = &mut node.cone {
                        config.static_libraries.clear();
                    }
                }
            }
            return Ok(prepared);
        }
    }
    let standalone = match &request.members {
        PackageMemberSelectionV1::SingleFile { dependencies } => {
            let source = request
                .input
                .as_ref()
                .expect("validated single-file request");
            Some(standalone::Root::Script {
                source,
                dependencies,
            })
        }
        _ => registry_root,
    };
    if let Some(root) = standalone {
        let (prepared, inputs) = standalone::prepare(&request, root, &cache, progress)?;
        record.publish(&prepared, &inputs)?;
        return Ok(prepared);
    }
    let installing = matches!(
        request.members,
        PackageMemberSelectionV1::InstallPath { .. }
    );
    let mut request = resolve_request(request, &cache)?;
    request.progress = progress;
    let resolved = crate::resolve::resolve_with_sources(request, local_sources_only)?;
    let inputs = record::Inputs::capture(&resolved)?;
    let entries = if installing {
        let root = &resolved.roots[0];
        Some(install::entries(&root.inputs[&root.solution.root])?)
    } else {
        None
    };
    let mut prepared = project(resolved)?;
    prepared.install = entries;
    record.publish(&prepared, &inputs)?;
    Ok(prepared)
}

fn resolve_request(
    request: PrepareRequestV1,
    cache: &crate::cache::PackageCache,
) -> PmResult<ResolveRequest> {
    Ok(ResolveRequest {
        cwd: path(&request.cwd)?,
        input: request.input.as_ref().map(path).transpose()?,
        subprojects: request.subprojects,
        members: match request.members {
            PackageMemberSelectionV1::InstallPath { member } => MemberSelection::Install(member),
            PackageMemberSelectionV1::SingleFile { .. }
            | PackageMemberSelectionV1::Install { .. } => {
                return Err(PmError::new(
                    scoop_source::DiagnosticCode::E2018,
                    "workspace metadata requires a manifest",
                ));
            }
            PackageMemberSelectionV1::Default => MemberSelection::Default,
            PackageMemberSelectionV1::All => MemberSelection::All,
            PackageMemberSelectionV1::Packages { keys } => MemberSelection::Packages(keys),
        },
        purpose: match request.purpose {
            CompilationPurpose::Production => Purpose::Production,
            CompilationPurpose::Test => Purpose::Test,
        },
        target: request.target,
        sysroot: path(&request.sysroot)?,
        rebuild_cones: request.rebuild_cones.into_iter().collect(),
        system_library_root: request.system_library_root.as_ref().map(path).transpose()?,
        artifact_roots: request
            .artifact_roots
            .iter()
            .map(path)
            .collect::<PmResult<_>>()?,
        package_cache: Some(cache.root().to_owned()),
        lockfile: request.lockfile.as_ref().map(path).transpose()?,
        progress: None,
        lock_mode: if request.locked {
            LockMode::Locked
        } else {
            LockMode::Normal
        },
        require_native: request.require_native,
        offline: request.offline,
        update: None,
        precise: None,
    })
}

fn project(resolved: ResolvedWorkspace) -> PmResult<PreparedWorkspaceV1> {
    Ok(PreparedWorkspaceV1 {
        install: None,
        version: PACKAGE_PROTOCOL_VERSION,
        workspace: host(&resolved.workspace.root)?,
        lockfile: host(&resolved.lockfile)?,
        resolutions: resolved
            .roots
            .into_iter()
            .map(project_root)
            .collect::<PmResult<_>>()?,
    })
}

fn project_root(root: ResolvedRoot) -> PmResult<PreparedResolutionV1> {
    project_graph(&root.resolution, &root.inputs, &root.build_dependencies)
}

fn project_graph(
    graph: &crate::lockfile::LockedResolution,
    inputs: &std::collections::BTreeMap<Key, PackageInput>,
    tools: &crate::catalog::BuildDependencies,
) -> PmResult<PreparedResolutionV1> {
    let mut nodes = Vec::with_capacity(graph.nodes.len());
    for node in &graph.nodes {
        let input = &inputs[&Key::from_coordinate(&node.coordinate)];
        let include_tests =
            graph.purpose == Purpose::Test && node.coordinate == graph.root_coordinate;
        nodes.push(PreparedNodeV1 {
            cone: project_input(input, node, &graph.target, include_tests)?,
            dependencies: node.dependencies.clone(),
            test_dependencies: node.test_dependencies.clone(),
            build_dependencies: project_builds(node, tools)?,
        });
    }
    Ok(PreparedResolutionV1 {
        root: graph.root.clone(),
        coordinate: graph.root_coordinate.clone(),
        purpose: match graph.purpose {
            Purpose::Production => CompilationPurpose::Production,
            Purpose::Test => CompilationPurpose::Test,
        },
        target: graph.target.clone(),
        nodes,
    })
}

fn project_builds(
    node: &crate::lockfile::LockedNode,
    tools: &crate::catalog::BuildDependencies,
) -> PmResult<std::collections::BTreeMap<String, PreparedResolutionV1>> {
    node.build_dependencies
        .iter()
        .map(|(name, graph)| {
            let tool = &tools[&Key::from_coordinate(&node.coordinate)][name];
            Ok((
                name.clone(),
                project_graph(graph, &tool.inputs, &tool.build_dependencies)?,
            ))
        })
        .collect()
}

fn project_input(
    input: &PackageInput,
    node: &crate::lockfile::LockedNode,
    target: &str,
    include_tests: bool,
) -> PmResult<PreparedConeV1> {
    Ok(match input {
        PackageInput::Source {
            member,
            native_root,
            ..
        } => PreparedConeV1::Source {
            shared_source: matches!(
                &node.source,
                crate::lockfile::LockedSource::Git { .. }
                    | crate::lockfile::LockedSource::Registry { .. }
            ),
            config: Box::new(expand_member(
                member,
                native_root.as_deref().map(|path| (target, path)),
                &node.dependencies,
                include_tests.then_some(node.test_dependencies.as_slice()),
            )?),
        },
        PackageInput::Prebuilt { path, summary } => PreparedConeV1::Prebuilt {
            artifact: host(path)?,
            summary: summary.clone(),
        },
    })
}

fn expand_member(
    member: &crate::WorkspaceMember,
    native: Option<(&str, &Path)>,
    dependencies: &[ConeCoordinate],
    tests: Option<&[ConeCoordinate]>,
) -> PmResult<ExpandedConeInputV1> {
    let manifest = ParsedConeManifest::bind_package(
        &member.document,
        member.cone.coordinate.clone(),
        dependencies,
        tests,
    )
    .map_err(|error| {
        PmError::new(
            error.code(),
            format!("{}: {error}", member.manifest.display()),
        )
    })?;
    Ok(ExpandedConeInputV1 {
        input_root: host(&member.input_directory)?,
        root: host(&member.directory)?,
        manifest_path: host(&member.manifest)?,
        manifest_text: member.manifest_text.clone(),
        manifest,
        metadata: member.cone.metadata.clone(),
        static_libraries: native
            .into_iter()
            .flat_map(|(triple, root)| {
                member
                    .cone
                    .native
                    .static_files(triple)
                    .map(move |(name, path)| {
                        Ok((name.to_owned(), host(&root.join(path.as_path()))?))
                    })
            })
            .collect::<PmResult<_>>()?,
    })
}

/// Bind a library source to the application's resolved edges without resolving a second graph.
pub fn bind_library(
    directory: &Path,
    coordinate: &ConeCoordinate,
    target: &str,
    dependencies: &[ConeCoordinate],
) -> PmResult<Option<ExpandedConeInputV1>> {
    let cache = crate::cache::PackageCache::resolve(directory, None)?;
    let workspace = crate::Workspace::discover_cached(
        directory,
        Some(directory),
        &cache,
        None,
        Default::default(),
    )?;
    let Some(member) = workspace
        .members
        .get(&Key::from_coordinate(coordinate))
        .filter(|member| {
            &member.cone.coordinate == coordinate && member.cone.kind == RequestedConeKind::Library
        })
    else {
        return Ok(None);
    };
    let selection = scoop_toolchain::select_compilation_target(target)
        .map_err(|error| PmError::new(error.code(), error.to_string()))?;
    let target = scoop_toolchain::source_target(selection.id())
        .map_err(|error| PmError::new(error.code(), error.to_string()))?;
    if member
        .document
        .cone
        .as_ref()
        .and_then(|cone| cone.supported_targets.as_ref())
        .is_some_and(|targets| !targets.value.iter().any(|triple| triple == target.triple))
    {
        return Ok(None);
    }
    let mut actual: std::collections::BTreeMap<_, _> = dependencies
        .iter()
        .map(|edge| (Key::from_coordinate(edge), edge))
        .collect();
    let mismatch = |key: &Key| {
        PmError::new(
            scoop_source::DiagnosticCode::E2106,
            format!(
                "source {} for {coordinate} disagrees with the resolved dependency {key}",
                member.manifest.display()
            ),
        )
    };
    for (key, declaration) in &member.cone.dependencies {
        if declaration
            .when
            .as_ref()
            .is_some_and(|condition| !condition.matches(&target))
        {
            continue;
        }
        let edge = actual.remove(key).ok_or_else(|| mismatch(key))?;
        if let Some(range) = &declaration.request.requirement {
            let version = semver::Version::parse(edge.version()).map_err(|_| mismatch(key))?;
            if !range.matches(&version) {
                return Err(mismatch(key));
            }
        }
    }
    if let Some((key, _)) = actual
        .into_iter()
        .find(|(_, edge)| **edge != ConeCoordinate::reserved_core())
    {
        return Err(mismatch(&key));
    }
    expand_member(
        member,
        Some((target.triple, &member.directory)),
        dependencies,
        None,
    )
    .map(Some)
}

fn path(carrier: &HostPathCarrier) -> PmResult<std::path::PathBuf> {
    carrier
        .to_path_buf()
        .map_err(|error| PmError::new(scoop_source::DiagnosticCode::E2502, error.to_string()))
}

fn host(path: &Path) -> PmResult<HostPathCarrier> {
    HostPathCarrier::from_path(path)
        .map_err(|error| PmError::new(scoop_source::DiagnosticCode::ICE2501, error.to_string()))
}
