//! Source metadata and local inputs used by resolution and preparation.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use scoop_identity::{ConeCoordinate, RequestedConeKind};
use scoop_manifest::{
    DependencyCoordinateKey as Key,
    package::{GitReference, GitSource, RegistryUrl},
};

use crate::{
    ExpandedDependency, ManifestOrigin, PmError, PmResult, Workspace, WorkspaceMember,
    cache::{FileStamp, PackageCache},
    lockfile::{LockedSource, Purpose},
    resolver::{
        Candidate, Choice, Requirement, ResolvePolicy, Solution, SourceRequest, reference_key,
    },
    sources::{
        git::{self, GitCheckout},
        registry::{self, RegistryClient, RegistryIndex, RegistryVersion},
    },
};

mod artifacts;
mod build;
pub use build::{BuildDependencies, ResolvedGenerator};
mod remote;
mod requirements;

#[derive(Clone, Debug)]
pub enum PackageInput {
    Source {
        member: Box<WorkspaceMember>,
        build_requirements: Vec<Requirement>,
        native_root: Option<PathBuf>,
    },
    Prebuilt {
        path: PathBuf,
        summary: Box<scoop_slib::ArtifactManifestSummaryV1>,
    },
}

#[derive(Clone, Debug)]
pub struct CatalogOptions {
    pub lock_directory: PathBuf,
    pub target: scoop_lir::CompilationTarget,
    pub sysroot: PathBuf,
    pub rebuild_cones: std::collections::BTreeSet<Key>,
    pub system_library_root: Option<PathBuf>,
    pub artifact_roots: Vec<PathBuf>,
    pub default_registry: Option<RegistryUrl>,
    pub offline: bool,
    pub require_native: bool,
    /// Metadata inspection must not materialize sources even from cached objects/archives.
    pub local_sources_only: bool,
}

#[derive(Clone)]
enum Context {
    Local,
    Git(GitCheckout),
}

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
enum SourceCacheKey {
    Path(PathBuf),
    Git {
        repository: String,
        commit: String,
        subdir: String,
    },
}

pub struct Catalog<'a> {
    cache: &'a PackageCache,
    http: RegistryClient<'a>,
    policy: ResolvePolicy,
    options: CatalogOptions,
    overrides: BTreeMap<Key, ExpandedDependency>,
    inputs: BTreeMap<PathBuf, FileStamp>,
    missing_inputs: BTreeSet<PathBuf>,
    packages: BTreeMap<(Key, Choice), PackageInput>,
    source_candidates: BTreeMap<SourceCacheKey, Candidate>,
    indexes: BTreeMap<(String, Key), RegistryIndex>,
    refreshable_indexes: BTreeSet<Key>,
    versions: BTreeMap<(Key, Choice), RegistryVersion>,
    git_refs: BTreeMap<(String, String), GitCheckout>,
    overlays: crate::workspace::ManifestOverlays,
}

impl<'a> Catalog<'a> {
    pub fn new(
        cache: &'a PackageCache,
        workspace: &Workspace,
        policy: &ResolvePolicy,
        options: CatalogOptions,
        progress: Option<&'a crate::progress::Progress>,
    ) -> Self {
        let overrides = workspace
            .document
            .overrides
            .iter()
            .map(|(key, request)| {
                (
                    key.clone(),
                    ExpandedDependency {
                        when: None,
                        request: request.clone(),
                        origin: ManifestOrigin {
                            manifest: workspace.manifest.clone(),
                            span: request.span.clone(),
                        },
                        inherited_at: None,
                        base: workspace.root.clone(),
                        registry: workspace.document.registry.clone(),
                    },
                )
            })
            .collect();
        Self {
            overlays: workspace.overlays.clone(),
            overrides,
            inputs: workspace.inputs.iter().cloned().collect(),
            missing_inputs: workspace.missing_inputs.clone(),
            ..Self::standalone(cache, policy, options, progress)
        }
    }

    pub(crate) fn standalone(
        cache: &'a PackageCache,
        policy: &ResolvePolicy,
        options: CatalogOptions,
        progress: Option<&'a crate::progress::Progress>,
    ) -> Self {
        Self {
            overlays: Default::default(),
            cache,
            http: RegistryClient::new(cache, progress),
            policy: policy.clone(),
            options,
            overrides: BTreeMap::new(),
            inputs: BTreeMap::new(),
            missing_inputs: BTreeSet::new(),
            packages: BTreeMap::new(),
            source_candidates: BTreeMap::new(),
            indexes: BTreeMap::new(),
            refreshable_indexes: BTreeSet::new(),
            versions: BTreeMap::new(),
            git_refs: BTreeMap::new(),
        }
    }

    pub fn root(&mut self, member: &WorkspaceMember, purpose: Purpose) -> PmResult<Candidate> {
        let source = LockedSource::Path {
            path: self.lock_path(&member.directory)?,
        };
        let candidate = self.register_source(member.clone(), source, &Context::Local, purpose)?;
        if let Some(reason) = &candidate.target_mismatch {
            let declaration = member
                .document
                .cone
                .as_ref()
                .expect("workspace member has a Cone");
            let field = declaration
                .supported_targets
                .as_ref()
                .expect("restricted target");
            return Err(PmError::new(
                scoop_source::DiagnosticCode::E2110,
                format!("{}: {reason}", candidate.coordinate),
            )
            .at(ManifestOrigin {
                manifest: member.manifest.clone(),
                span: field.span.clone(),
            }));
        }
        Ok(candidate)
    }

    pub(crate) fn update_policy(&mut self, policy: &ResolvePolicy) {
        self.indexes
            .retain(|(_, key), _| self.policy.updating(key) || !policy.updating(key));
        self.refreshable_indexes.retain(|key| !policy.updating(key));
        self.policy = policy.clone();
    }

    pub(crate) fn can_refresh_index(&self, key: &Key) -> bool {
        self.refreshable_indexes.contains(key)
    }

    pub fn candidates(&mut self, requirement: &Requirement) -> PmResult<Vec<Candidate>> {
        if self.policy.strict && !self.policy.locked.contains_key(&requirement.key) {
            return Err(PmError::new(
                scoop_source::DiagnosticCode::E2111,
                format!(
                    "Cone.lock does not include {__diagnostic_arg0}",
                    __diagnostic_arg0 = requirement.key
                ),
            )
            .with_help(
                scoop_source::DiagnosticCode::H2101,
                "resolve without --locked".to_owned(),
            ));
        }
        let result = match &requirement.source {
            SourceRequest::Path(path) => self.local(path, &Context::Local).map(|node| vec![node]),
            SourceRequest::Git { source, base } => {
                self.git(requirement, source, base).map(|node| vec![node])
            }
            SourceRequest::GitPath { checkout, subdir } => self
                .local(&checkout.root.join(subdir), &Context::Git(checkout.clone()))
                .map(|node| vec![node]),
            SourceRequest::Registry(registry) => self.registry(requirement, registry),
            SourceRequest::Artifact(path) => {
                let source = self
                    .lock_path(path)
                    .map(|path| LockedSource::Artifact { path });
                source
                    .and_then(|source| self.artifact(path, source))
                    .map(|node| vec![node])
            }
            SourceRequest::Default(_)
            | SourceRequest::ImplicitCore
            | SourceRequest::ExactArtifact(_) => self.search_artifacts(requirement),
        };
        result.map_err(|mut error| {
            error.origins.extend(requirement.origins.clone());
            error
        })
    }

    pub fn input(&self, candidate: &Candidate) -> &PackageInput {
        &self.packages[&(candidate.key(), candidate.choice())]
    }

    pub fn check_inputs(&self) -> PmResult<()> {
        for (path, stamp) in &self.inputs {
            stamp.unchanged(path)?;
        }
        Ok(())
    }

    pub(crate) fn input_stamps(&self) -> &BTreeMap<PathBuf, FileStamp> {
        &self.inputs
    }

    pub(crate) fn missing_inputs(&self) -> &BTreeSet<PathBuf> {
        &self.missing_inputs
    }

    fn observe_presence(&mut self, path: &Path) -> PmResult<bool> {
        match FileStamp::optional(path)? {
            Some(stamp) => {
                self.inputs.insert(path.to_owned(), stamp);
                Ok(true)
            }
            None => {
                self.missing_inputs.insert(path.to_owned());
                Ok(false)
            }
        }
    }

    pub fn materialize(&mut self, solution: &Solution) -> PmResult<()> {
        for candidate in solution.packages.values() {
            if let LockedSource::Registry {
                registry, native, ..
            } = &candidate.source
            {
                let version = &self.versions[&(candidate.key(), candidate.choice())];
                let cached = if self.options.local_sources_only {
                    registry::cached(self.cache, registry, &candidate.coordinate, version)?
                        .ok_or_else(|| {
                            PmError::new(
                                scoop_source::DiagnosticCode::E2112,
                                format!(
                                    "sources for {__diagnostic_arg0} are not cached",
                                    __diagnostic_arg0 = candidate.coordinate
                                ),
                            )
                            .with_help(
                                scoop_source::DiagnosticCode::H2102,
                                "run scoop pm fetch".to_owned(),
                            )
                        })?
                } else {
                    registry::fetch(
                        &self.http,
                        registry,
                        &candidate.coordinate,
                        version,
                        self.options.offline,
                    )?
                };
                let native_root = match (self.options.require_native, native) {
                    (true, Some(archive)) => Some(registry::fetch_native(
                        &self.http,
                        registry,
                        &candidate.coordinate,
                        self.options.target.canonical_triple(),
                        archive,
                        &cached.document,
                        self.options.offline,
                    )?),
                    _ => None,
                };
                if let Some(path) = &native_root {
                    self.observe_presence(path)?;
                }
                let member =
                    Workspace::packaged(cached.root, cached.manifest_text, cached.document)?;
                self.packages.insert(
                    (candidate.key(), candidate.choice()),
                    PackageInput::Source {
                        build_requirements: self.build_requirements(
                            &member,
                            &Context::Local,
                            Some(registry),
                        )?,
                        member: Box::new(member),
                        native_root,
                    },
                );
            }
        }
        for (key, candidate) in &solution.packages {
            // A selected library is rebuilt from source against the current profile.
            // Its old binary supplies dependency coordinates only.
            if self.options.rebuild_cones.contains(key) {
                continue;
            }
            for requirement in &candidate.dependencies {
                if let Some(expected) = &requirement.artifact
                    && let PackageInput::Prebuilt { summary, .. } =
                        self.input(&solution.packages[&requirement.key])
                    && summary.dependency_record() != *expected
                {
                    return Err(PmError::new(
                        scoop_source::DiagnosticCode::E2108,
                        format!("{__diagnostic_arg0} requires a different semantic fingerprint of {__diagnostic_arg1}" , __diagnostic_arg0 = candidate.coordinate, __diagnostic_arg1 = expected.coordinate()),
                    ) .with_help(scoop_source::DiagnosticCode::H2302, "rebuild the upstream artifact from its source".to_owned()));
                }
            }
        }
        self.check_inputs()
    }

    fn local(&mut self, directory: &Path, context: &Context) -> PmResult<Candidate> {
        let input_directory = directory;
        let git_subdir = match context {
            Context::Git(checkout) => Some(relative(directory, &checkout.root)?),
            Context::Local => None,
        };
        let directory =
            std::fs::canonicalize(directory).map_err(|error| PmError::io(directory, error))?;
        let cache_key = match context {
            Context::Local => SourceCacheKey::Path(directory.clone()),
            Context::Git(checkout) => SourceCacheKey::Git {
                repository: checkout.repository.clone(),
                commit: checkout.commit.clone(),
                subdir: git_subdir.clone().expect("Git context has a subdir"),
            },
        };
        if let Some(candidate) = self.source_candidates.get(&cache_key) {
            return Ok(candidate.clone());
        }
        let boundary = match context {
            Context::Git(checkout) => Some(checkout.root.as_path()),
            _ => None,
        };
        let workspace = Workspace::discover_cached(
            &directory,
            Some(input_directory),
            self.cache,
            boundary,
            self.overlays.clone(),
        )?;
        self.inputs.extend(workspace.inputs);
        self.missing_inputs.extend(workspace.missing_inputs);
        let member = workspace
            .members
            .into_values()
            .find(|member| member.directory == directory)
            .ok_or_else(|| {
                PmError::new(
                    scoop_source::DiagnosticCode::E2002,
                    format!(
                        "{} is a virtual workspace; select a Cone subdirectory",
                        directory.display()
                    ),
                )
            })?;
        let source = match context {
            Context::Git(checkout) => LockedSource::Git {
                git: checkout.repository.clone(),
                commit: checkout.commit.clone(),
                subdir: git_subdir.expect("Git context has a subdir"),
                references: Vec::new(),
            },
            Context::Local => LockedSource::Path {
                path: self.lock_path(&directory)?,
            },
        };
        let candidate = self.register_source(member, source, context, Purpose::Production)?;
        self.source_candidates.insert(cache_key, candidate.clone());
        Ok(candidate)
    }

    fn register_source(
        &mut self,
        member: WorkspaceMember,
        source: LockedSource,
        context: &Context,
        purpose: Purpose,
    ) -> PmResult<Candidate> {
        let supported = member
            .document
            .cone
            .as_ref()
            .and_then(|cone| cone.supported_targets.as_ref());
        let target_mismatch = self.target_mismatch(supported.map(|field| field.value.as_slice()));
        let dependencies = if target_mismatch.is_none() {
            self.source_requirements(&member, context, purpose)?
        } else {
            Vec::new()
        };
        let candidate = Candidate {
            coordinate: member.cone.coordinate.clone(),
            kind: member.cone.kind,
            source,
            dependencies,
            target_mismatch,
            yanked: false,
        };
        self.packages.insert(
            (candidate.key(), candidate.choice()),
            PackageInput::Source {
                build_requirements: self.build_requirements(&member, context, None)?,
                native_root: self
                    .options
                    .require_native
                    .then(|| member.directory.clone()),
                member: Box::new(member),
            },
        );
        Ok(candidate)
    }

    fn target_mismatch(&self, supported: Option<&[String]>) -> Option<String> {
        let triple = self.options.target.canonical_triple();
        supported
            .filter(|targets| !targets.iter().any(|target| target == triple))
            .map(|targets| {
                format!(
                    "does not support target {triple}; supported targets: {}",
                    targets.join(", ")
                )
            })
    }

    fn lock_path(&self, path: &Path) -> PmResult<String> {
        relative(path, &self.options.lock_directory)
    }
}

fn relative(path: &Path, base: &Path) -> PmResult<String> {
    let path = pathdiff::diff_paths(path, base).unwrap_or_else(|| path.to_owned());
    let text = path.to_str().ok_or_else(|| {
        PmError::new(
            scoop_source::DiagnosticCode::E2002,
            "portable Cone.lock source paths require UTF-8",
        )
    })?;
    Ok(if text.is_empty() {
        ".".into()
    } else if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.into()
    })
}

fn lexical(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                result.pop();
            }
            other => result.push(other.as_os_str()),
        }
    }
    result
}
