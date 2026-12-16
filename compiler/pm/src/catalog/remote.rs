use super::*;

impl Catalog<'_> {
    pub(super) fn git(
        &mut self,
        requirement: &Requirement,
        source: &GitSource,
        base: &Path,
    ) -> PmResult<Candidate> {
        let repository = git::repository_url(&source.repository, base)?;
        let reference = reference_key(&source.reference);
        let pinned = self
            .policy
            .locked
            .get(&requirement.key)
            .and_then(|node| match &node.source {
                LockedSource::Git {
                    git,
                    commit,
                    subdir,
                    references,
                } if *git == repository
                    && subdir == source.subdir.as_str()
                    && references.contains(&reference) =>
                {
                    Some(commit.clone())
                }
                _ => None,
            });
        if self.policy.strict && pinned.is_none() {
            return Err(PmError::new(
                scoop_source::DiagnosticCode::E2111,
                format!(
                    "Cone.lock does not record {reference} for {__diagnostic_arg0}",
                    __diagnostic_arg0 = requirement.key
                ),
            )
            .with_help(
                scoop_source::DiagnosticCode::H2101,
                "resolve without --locked".to_owned(),
            ));
        }
        let precise = self
            .policy
            .precise
            .as_ref()
            .filter(|(key, _)| *key == requirement.key)
            .map(|(_, value)| value.clone());
        if let Some(commit) = &precise
            && (!matches!(commit.len(), 40 | 64)
                || !commit
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)))
        {
            return Err(PmError::new(
                scoop_source::DiagnosticCode::E2115,
                "Git --precise requires a full lowercase commit ID",
            ));
        }
        let pinned = precise.or_else(|| {
            if self.policy.updating(&requirement.key) {
                None
            } else {
                pinned
            }
        });
        let ref_key = (
            repository.clone(),
            pinned
                .as_ref()
                .map(|commit| format!("commit:{commit}"))
                .unwrap_or(reference),
        );
        let checkout = match self.git_refs.get(&ref_key) {
            Some(checkout) => checkout.clone(),
            None => {
                let checkout = if self.options.local_sources_only {
                    let commit = pinned.as_deref().ok_or_else(|| {
                        PmError::new(
                            scoop_source::DiagnosticCode::E2111,
                            "metadata requires a locked Git commit".to_owned(),
                        )
                        .with_help(
                            scoop_source::DiagnosticCode::H2101,
                            "run scoop pm resolve".to_owned(),
                        )
                    })?;
                    git::cached_checkout(self.cache, &repository, commit)?.ok_or_else(|| {
                        PmError::new(
                            scoop_source::DiagnosticCode::E2112,
                            format!("Git checkout {repository}#{commit} is not cached"),
                        )
                        .with_help(
                            scoop_source::DiagnosticCode::H2102,
                            "run scoop pm fetch".to_owned(),
                        )
                    })?
                } else {
                    git::checkout(
                        self.cache,
                        source,
                        base,
                        pinned.as_deref(),
                        self.options.offline,
                    )?
                };
                self.git_refs.insert(ref_key, checkout.clone());
                checkout
            }
        };
        self.local(
            &checkout.root.join(source.subdir.as_path()),
            &Context::Git(checkout.clone()),
        )
    }

    pub(super) fn registry(
        &mut self,
        requirement: &Requirement,
        registry: &RegistryUrl,
    ) -> PmResult<Vec<Candidate>> {
        let locked_source = self.policy.locked.get(&requirement.key).is_some_and(|node| {
            matches!(&node.source, LockedSource::Registry { registry: locked, .. } if locked == registry)
        });
        if self.policy.strict && !locked_source {
            return Err(PmError::new(
                scoop_source::DiagnosticCode::E2111,
                format!(
                    "Cone.lock does not record registry {registry} for {}",
                    requirement.key
                ),
            )
            .with_help(
                scoop_source::DiagnosticCode::H2101,
                "resolve without --locked".to_string(),
            ));
        }
        let key = (registry.to_string(), requirement.key.clone());
        if !self.indexes.contains_key(&key) {
            let cache_path = self
                .cache
                .registry(registry)
                .join("index")
                .join(requirement.key.group())
                .join(format!("{}.json", requirement.key.name()));
            let was_cached = !registry.is_local()
                && cache_path
                    .try_exists()
                    .map_err(|error| PmError::io(&cache_path, error))?;
            if self.options.local_sources_only && !registry.is_local() && !was_cached {
                return Err(PmError::new(
                    scoop_source::DiagnosticCode::E2112,
                    format!(
                        "registry metadata for {__diagnostic_arg0} is not cached",
                        __diagnostic_arg0 = requirement.key
                    ),
                )
                .with_help(
                    scoop_source::DiagnosticCode::H2102,
                    "run scoop pm fetch".to_owned(),
                ));
            }
            let index = registry::load_index(
                &self.http,
                registry,
                &requirement.key,
                self.options.offline,
                self.policy.updating(&requirement.key) || !locked_source,
            )?;
            if was_cached
                && locked_source
                && !self.options.offline
                && !self.policy.updating(&requirement.key)
            {
                self.refreshable_indexes.insert(requirement.key.clone());
            }
            self.indexes.insert(key.clone(), index);
        }
        let mut result = Vec::new();
        for version in &self.indexes[&key].versions {
            let candidate = self.registry_candidate(&requirement.key, registry, version)?;
            self.versions
                .insert((candidate.key(), candidate.choice()), version.clone());
            result.push(candidate);
        }
        Ok(result)
    }

    pub(crate) fn registry_root(
        &mut self,
        key: &Key,
        registry: &RegistryUrl,
        version: RegistryVersion,
    ) -> PmResult<Candidate> {
        let candidate = self.registry_candidate(key, registry, &version)?;
        self.versions
            .insert((key.clone(), candidate.choice()), version);
        Ok(candidate)
    }

    fn registry_candidate(
        &self,
        key: &Key,
        registry: &RegistryUrl,
        version: &RegistryVersion,
    ) -> PmResult<Candidate> {
        let coordinate =
            ConeCoordinate::new(key.group(), key.name(), &version.version).map_err(|error| {
                PmError::new(scoop_source::DiagnosticCode::E2010, error.to_string())
            })?;
        let target_mismatch = self.target_mismatch(version.supported_targets.as_deref());
        let dependencies = if target_mismatch.is_none() {
            self.index_requirements(&coordinate, &version.dependencies, registry)?
        } else {
            Vec::new()
        };
        Ok(Candidate {
            coordinate,
            kind: version.kind,
            source: LockedSource::Registry {
                registry: registry.clone(),
                archive: version.archive.clone(),
                sha256: version.sha256.clone(),
                native: version
                    .native_archives
                    .get(self.options.target.target().contract().canonical_triple())
                    .cloned(),
            },
            dependencies,
            yanked: version.yanked,
            target_mismatch,
        })
    }
}
