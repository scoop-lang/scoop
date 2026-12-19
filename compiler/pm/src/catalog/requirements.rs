use scoop_manifest::package::PackageSource;

use super::*;

impl Catalog<'_> {
    pub(super) fn source_requirements(
        &self,
        member: &WorkspaceMember,
        context: &Context,
        purpose: Purpose,
    ) -> PmResult<Vec<Requirement>> {
        let target = self.dependency_target()?;
        let mut result = Vec::new();
        let production = member.cone.dependencies.iter().map(|(k, v)| (k, v, false));
        let tests = (purpose == Purpose::Test)
            .then_some(&member.cone.test_dependencies)
            .into_iter()
            .flatten()
            .map(|(k, v)| (k, v, true));
        for (key, dependency, test) in production.chain(tests) {
            if dependency
                .when
                .as_ref()
                .is_none_or(|when| when.matches(&target))
            {
                result.push(self.requirement(key, dependency, context, test)?);
            }
        }
        self.include_core(&member.cone.coordinate, &mut result)?;
        Ok(result)
    }

    pub(super) fn build_requirements(
        &self,
        member: &WorkspaceMember,
        context: &Context,
        published: Option<&RegistryUrl>,
    ) -> PmResult<Vec<Requirement>> {
        let target = self.dependency_target()?;
        let mut requirements = Vec::new();
        for (key, declaration) in &member.cone.build_dependencies {
            if declaration
                .when
                .as_ref()
                .is_some_and(|when| !when.matches(&target))
            {
                continue;
            }
            let mut edge = self.requirement(key, declaration, context, false)?;
            // A generator is a source executable, never a target .slib.
            if let SourceRequest::Default(default) = &edge.source {
                let registry = published
                    .filter(|url| !url.is_local() && !self.overrides.contains_key(key))
                    .unwrap_or(default);
                edge.source = SourceRequest::Registry(registry.clone());
            }
            if matches!(
                edge.source,
                SourceRequest::Artifact(_) | SourceRequest::ImplicitCore
            ) {
                return Err(PmError::new(
                    scoop_source::DiagnosticCode::E2014,
                    format!("build dependency {key} must be a source executable"),
                )
                .at(declaration.origin.clone()));
            }
            requirements.push(edge);
        }
        Ok(requirements)
    }

    fn dependency_target(&self) -> PmResult<scoop_manifest::SourceTarget<'static>> {
        scoop_toolchain::source_target(self.options.target.id())
            .map_err(|error| PmError::new(error.code(), error.to_string()))
    }

    fn include_core(
        &self,
        coordinate: &ConeCoordinate,
        result: &mut Vec<Requirement>,
    ) -> PmResult<()> {
        let core = ConeCoordinate::reserved_core();
        let key = Key::from_coordinate(&core);
        let fixed = "=0.1.0".parse().expect("core requirement is valid");
        if *coordinate != core {
            if let Some(edge) = result.iter_mut().find(|edge| edge.key == key) {
                // Core remains a production edge when a Test root selects its source.
                edge.test = false;
                if !edge.versions.contains(&fixed) {
                    edge.versions.push(fixed);
                }
            } else {
                let mut edge = Requirement {
                    key,
                    versions: vec![fixed],
                    source: SourceRequest::ImplicitCore,
                    origins: Vec::new(),
                    test: false,
                    artifact: None,
                };
                self.apply_override(&mut edge)?;
                result.push(edge);
            }
        }
        Ok(())
    }

    fn requirement(
        &self,
        key: &Key,
        dependency: &ExpandedDependency,
        context: &Context,
        test: bool,
    ) -> PmResult<Requirement> {
        // Resolve only the replacement when an override supplies the locator.
        let mut versions: Vec<_> = dependency.request.requirement.iter().cloned().collect();
        let mut origins = vec![dependency.origin.clone()];
        origins.extend(dependency.inherited_at.clone());
        let source = if let Some(replacement) = self.overrides.get(key) {
            versions.extend(replacement.request.requirement.clone());
            origins.push(replacement.origin.clone());
            self.request_source(key, replacement, &Context::Local)?
        } else {
            self.request_source(key, dependency, context)?
        };
        Ok(Requirement {
            key: key.clone(),
            versions,
            source,
            origins,
            test,
            artifact: None,
        })
    }

    pub(super) fn apply_override(&self, requirement: &mut Requirement) -> PmResult<()> {
        if let Some(replacement) = self.overrides.get(&requirement.key) {
            requirement.source =
                self.request_source(&requirement.key, replacement, &Context::Local)?;
            requirement
                .versions
                .extend(replacement.request.requirement.clone());
            requirement.origins.push(replacement.origin.clone());
        }
        Ok(())
    }

    fn request_source(
        &self,
        key: &Key,
        declaration: &ExpandedDependency,
        context: &Context,
    ) -> PmResult<SourceRequest> {
        Ok(match &declaration.request.source {
            PackageSource::Path(path) => {
                let path = lexical(&declaration.base.join(path));
                match context {
                    Context::Git(checkout) => {
                        if !path.starts_with(&checkout.root) {
                            return Err(PmError::new(
                                scoop_source::DiagnosticCode::E2014,
                                format!("Git dependency {key} has a path outside its checkout"),
                            )
                            .at(declaration.origin.clone()));
                        }
                        SourceRequest::GitPath {
                            checkout: checkout.clone(),
                            subdir: relative(&path, &checkout.root)?,
                        }
                    }
                    Context::Local => SourceRequest::Path(path),
                }
            }
            PackageSource::Git(source) => SourceRequest::Git {
                source: source.clone(),
                base: declaration.base.clone(),
            },
            PackageSource::Registry(registry) => SourceRequest::Registry(registry.clone()),
            PackageSource::Artifact(path) => {
                if !matches!(context, Context::Local) {
                    return Err(PmError::new(
                        scoop_source::DiagnosticCode::E2014,
                        "remote packages cannot contain local artifact locators",
                    )
                    .at(declaration.origin.clone()));
                }
                SourceRequest::Artifact(lexical(&declaration.base.join(path)))
            }
            PackageSource::Default
                if *key == Key::from_coordinate(&ConeCoordinate::reserved_core()) =>
            {
                SourceRequest::ImplicitCore
            }
            PackageSource::Default => SourceRequest::Default(
                declaration
                    .registry
                    .clone()
                    .or_else(|| {
                        if matches!(context, Context::Local) {
                            self.options.default_registry.clone()
                        } else {
                            None
                        }
                    })
                    .unwrap_or_default(),
            ),
        })
    }

    pub(super) fn index_requirements(
        &self,
        coordinate: &ConeCoordinate,
        entries: &[registry::RegistryDependency],
        registry: &RegistryUrl,
    ) -> PmResult<Vec<Requirement>> {
        let target = self.dependency_target()?;
        let mut result = entries
            .iter()
            .filter(|entry| entry.when.as_ref().is_none_or(|when| when.matches(&target)))
            .map(|entry| {
                let source = match &entry.source {
                    registry::RegistrySource::Registry { registry } => {
                        SourceRequest::Registry(registry.clone())
                    }
                    registry::RegistrySource::Git {
                        git,
                        commit,
                        subdir,
                    } => SourceRequest::Git {
                        source: GitSource {
                            repository: git.clone(),
                            reference: GitReference::Revision(commit.clone()),
                            subdir: scoop_manifest::ConeRelativePath::new(subdir).map_err(
                                |message| {
                                    PmError::new(scoop_source::DiagnosticCode::E2012, message)
                                },
                            )?,
                        },
                        base: self.cache.root().to_owned(),
                    },
                    registry::RegistrySource::Sysroot
                        if entry.key == Key::from_coordinate(&ConeCoordinate::reserved_core()) =>
                    {
                        SourceRequest::ImplicitCore
                    }
                    registry::RegistrySource::Sysroot if registry.is_local() => {
                        SourceRequest::Default(
                            self.options.default_registry.clone().unwrap_or_default(),
                        )
                    }
                    registry::RegistrySource::Sysroot => SourceRequest::Default(registry.clone()),
                };
                let mut requirement = Requirement {
                    key: entry.key.clone(),
                    versions: vec![entry.version.clone()],
                    source,
                    origins: Vec::new(),
                    test: false,
                    artifact: None,
                };
                self.apply_override(&mut requirement)?;
                Ok(requirement)
            })
            .collect::<PmResult<Vec<_>>>()?;
        self.include_core(coordinate, &mut result)?;
        Ok(result)
    }
}

impl Catalog<'_> {
    /// A script supplies exact coordinates, with no enclosing workspace or overrides.
    pub(crate) fn single_file_root(
        &mut self,
        path: &Path,
        header: &[scoop_manifest::SingleFileDependency],
    ) -> PmResult<Candidate> {
        let mut dependencies = Vec::new();
        let mut seen = BTreeSet::new();
        for declaration in header {
            let coordinate = declaration.coordinate();
            let key = Key::from_coordinate(coordinate);
            let origins: Vec<_> = declaration
                .span()
                .map(|span| ManifestOrigin {
                    manifest: path.to_owned(),
                    span,
                })
                .into_iter()
                .collect();
            if !seen.insert(key.clone()) {
                let mut error = PmError::new(
                    scoop_source::DiagnosticCode::E2110,
                    format!("conflicting single-file versions for {key}"),
                );
                error.origins = origins;
                return Err(error);
            }
            let source = if *coordinate == ConeCoordinate::reserved_core() {
                SourceRequest::ImplicitCore
            } else {
                SourceRequest::Default(self.options.default_registry.clone().unwrap_or_default())
            };
            dependencies.push(Requirement {
                key,
                versions: vec![
                    format!("={}", coordinate.version())
                        .parse()
                        .expect("single-file coordinate is valid"),
                ],
                source,
                origins,
                test: false,
                artifact: None,
            });
        }
        Ok(Candidate {
            coordinate: ConeCoordinate::reserved_single_file(),
            kind: RequestedConeKind::Executable,
            source: LockedSource::Path { path: ".".into() },
            dependencies,
            yanked: false,
            target_mismatch: None,
        })
    }
}
