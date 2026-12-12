use super::*;
use crate::native_input::{DependencyProvider, NativeContent, NativeDependency, NativeFileKind};

impl DynamicInputs {
    pub fn read(
        native: &mut NativeInputs,
        roots: &[PathBuf],
        profile: &ValidatedFinalLinkProfile,
    ) -> Result<Self, LinkError> {
        let system = profile
            .system_provider()
            .map_err(|cause| error(cause.code(), cause))?;
        let file = system
            .files()
            .iter()
            .find(|file| file.relative_path() == system.root_stub())
            .ok_or_else(|| {
                error(
                    scoop_source::DiagnosticCode::E2305,
                    "system provider has no root stub",
                )
            })?;
        let input = NativeInputId::from_digest(
            file.digest(),
            file.byte_len(),
            NativeFileKind::TextStub,
            profile,
        )?;
        let id = DynamicProvider::id(input, scoop_toolchain::LIBSYSTEM_INSTALL_NAME, profile)?;
        let (exports, dependencies) = super::stub::entries(
            system.exports().clone(),
            system.previous_exports(),
            Vec::new(),
            true,
        );
        let provider = Arc::new(DynamicProvider {
            id,
            input,
            directive_only: false,
            declared_install_name: scoop_toolchain::LIBSYSTEM_INSTALL_NAME.into(),
            install_name: system.install_name().into(),
            current_version: system.current_version(),
            compatibility_version: system.compatibility_version(),
            exports,
            dependencies,
            rpaths: Vec::new(),
            locator: profile
                .startup_toolchain()
                .sdk_root()
                .map_err(|cause| error(scoop_source::DiagnosticCode::ICE2201, cause))?
                .join(system.root_stub()),
        });
        let mut result = Self {
            system: id,
            providers: BTreeMap::from([(id, provider)]),
            roots: BTreeSet::from([id]),
            edges: BTreeMap::new(),
            rpaths: BTreeSet::new(),
            stubs: BTreeMap::new(),
        };
        result.extend(native, roots, profile)?;
        Ok(result)
    }

    pub fn extend(
        &mut self,
        native: &mut NativeInputs,
        roots: &[PathBuf],
        profile: &ValidatedFinalLinkProfile,
    ) -> Result<(), LinkError> {
        let mut names = self
            .providers
            .values()
            .filter(|p| !p.directive_only)
            .map(|p| (p.declared_install_name.clone(), p.id))
            .collect();
        for file in native.ordered_files() {
            if let NativeContent::Dynamic(records) = &file.content {
                let root = records.first().ok_or_else(|| {
                    error(
                        scoop_source::DiagnosticCode::E2305,
                        "dynamic library has no root record",
                    )
                })?;
                locate::direct_runpath(root, roots, profile)?;
                self.roots.insert(root.id);
                for record in records {
                    self.insert(record.clone(), &mut names)?;
                }
            }
        }
        let mut pending: BTreeSet<_> = self.providers.keys().copied().collect();
        let mut visited = BTreeSet::new();
        while let Some(id) = pending.pop_first() {
            if !visited.insert(id) {
                continue;
            }
            let provider = self.providers[&id].clone();
            for (index, edge) in provider.dependencies.iter().enumerate() {
                match self.edges.get(&(id, index)) {
                    Some(LoadTarget::Provider { .. }) => continue,
                    Some(LoadTarget::AbsentWeak) if !names.contains_key(&edge.name) => continue,
                    _ => {}
                }
                if let LoadKind::Previous { current_version } = edge.kind {
                    let target = self.previous_target(&provider, edge, current_version, profile)?;
                    self.edges.insert(
                        (id, index),
                        LoadTarget::Provider {
                            id: target,
                            runpath: None,
                        },
                    );
                    continue;
                }
                // A relative load belongs to this parent, even when its spelling
                // coincides with an install name already present in the graph.
                let (target, runpath) = if edge.name.starts_with('/')
                    && let Some(target) = names.get(&edge.name)
                {
                    (*target, None)
                } else {
                    let Some(dependency) = locate::dependency(
                        &provider,
                        edge,
                        roots,
                        profile,
                        &mut native.observed_paths,
                    )?
                    else {
                        self.edges.insert((id, index), LoadTarget::AbsentWeak);
                        continue;
                    };
                    let NativeDependency {
                        file,
                        provider: DependencyProvider::MachO(target),
                    } = dependency.input
                    else {
                        return Err(error(
                            scoop_source::DiagnosticCode::E2305,
                            "Mach-O dependency resolved to a different object format",
                        ));
                    };
                    let NativeContent::Dynamic(records) = &file.content else {
                        return Err(error(
                            scoop_source::DiagnosticCode::E2305,
                            "dynamic dependency resolved to a static input",
                        ));
                    };
                    for record in records {
                        self.insert(record.clone(), &mut names)?;
                        pending.insert(record.id);
                    }
                    native.files.entry(file.id).or_insert(file);
                    (target, dependency.runpath)
                };
                let child = &self.providers[&target];
                if child.current_version < edge.compatibility_version {
                    return Err(error(
                        scoop_source::DiagnosticCode::E2305,
                        format!(
                            "dynamic dependency {} has incompatible version for {}",
                            child.install_name, provider.install_name
                        ),
                    ));
                }
                self.edges.insert(
                    (id, index),
                    LoadTarget::Provider {
                        id: target,
                        runpath,
                    },
                );
            }
        }
        Ok(())
    }

    // SDK previous-symbol directives can name a system image with no public stub.
    fn previous_target(
        &mut self,
        parent: &DynamicProvider,
        edge: &LoadDependency,
        current_version: u32,
        profile: &ValidatedFinalLinkProfile,
    ) -> Result<NativeDynamicProviderId, LinkError> {
        let input = parent.input;
        let id = DynamicProvider::id(input, &edge.name, profile)?;
        self.providers.entry(id).or_insert_with(|| {
            Arc::new(DynamicProvider {
                id,
                input,
                directive_only: true,
                declared_install_name: edge.name.clone(),
                install_name: edge.name.clone(),
                current_version,
                compatibility_version: edge.compatibility_version,
                exports: BTreeMap::new(),
                dependencies: Vec::new(),
                rpaths: Vec::new(),
                locator: parent.locator.clone(),
            })
        });
        Ok(id)
    }

    fn insert(
        &mut self,
        record: Arc<DynamicProvider>,
        names: &mut BTreeMap<String, NativeDynamicProviderId>,
    ) -> Result<(), LinkError> {
        if let Some(previous) = names.insert(record.declared_install_name.clone(), record.id)
            && previous != record.id
        {
            return Err(error(
                scoop_source::DiagnosticCode::E2306,
                format!(
                    "conflicting native providers for install name {}: {} and {}",
                    record.declared_install_name,
                    self.providers[&previous].locator.display(),
                    record.locator.display()
                ),
            ));
        }
        self.providers
            .entry(record.id)
            .and_modify(|current| {
                if current.directive_only {
                    *current = record.clone();
                }
            })
            .or_insert(record);
        Ok(())
    }

    pub fn project(
        &mut self,
        bindings: &BTreeMap<String, DynamicBinding>,
        roots: &[PathBuf],
        profile: &ValidatedFinalLinkProfile,
    ) -> Result<(), LinkError> {
        let mut by_name =
            BTreeMap::from([(&self.providers[&self.system].install_name, self.system)]);
        let mut imports: BTreeMap<_, BTreeMap<_, _>> = BTreeMap::new();
        for (symbol, binding) in bindings {
            let name = &self.providers[&binding.owner].install_name;
            let owner = *by_name.entry(name).or_insert(binding.owner);
            imports
                .entry(owner)
                .or_default()
                .insert(symbol.clone(), binding.interface);
        }
        // The fixed provider remains an explicit load input even without calls.
        imports.entry(self.system).or_default();
        for id in imports.keys() {
            if let Some(path) = locate::direct_runpath(&self.providers[id], roots, profile)? {
                self.rpaths.insert(path);
            }
        }
        let mut pending: BTreeSet<_> = imports.keys().copied().collect();
        let mut visited = BTreeSet::new();
        while let Some(id) = pending.pop_first() {
            if !visited.insert(id) {
                continue;
            }
            let provider = &self.providers[&id];
            for (index, edge) in provider.dependencies.iter().enumerate() {
                if matches!(edge.kind, LoadKind::Previous { .. }) {
                    continue;
                }
                let LoadTarget::Provider { id: child, runpath } = &self.edges[&(id, index)] else {
                    continue;
                };
                if let Some(path) = runpath {
                    self.rpaths.insert(path.clone());
                }
                pending.insert(*child);
            }
        }
        for (id, symbols) in imports {
            let provider = &self.providers[&id];
            let stub = scoop_toolchain::write_link_stub(
                profile.target().architecture(),
                platform(profile)?,
                &provider.install_name,
                provider.current_version,
                provider.compatibility_version,
                &symbols,
            )
            .map_err(|cause| error(cause.code(), cause))?;
            self.stubs.insert(id, stub);
        }
        Ok(())
    }
}
