use super::*;
use crate::native_input::{DependencyProvider, NativeContent, NativeDependency, NativeFileKind};
use crate::program::DefinitionOwner;

impl ElfNamespace {
    pub(super) fn read_graph(
        &mut self,
        native: &mut NativeInputs,
        roots: &[PathBuf],
        profile: &ValidatedFinalLinkProfile,
        conflicting_unwind_prefixes: &[&str],
    ) -> Result<(), LinkError> {
        self.roots = native
            .ordered_files()
            .iter()
            .filter(|file| {
                matches!(file.content, NativeContent::ElfDynamic(_))
                    && !self.system_inputs.contains_key(&file.id)
            })
            .map(|file| file.id)
            .collect();
        let mut names = BTreeMap::new();
        for id in self.roots.clone() {
            self.insert(native, id, &mut names)?;
        }
        let mut pending: BTreeSet<_> = self.roots.iter().copied().collect();
        let mut visited = BTreeSet::new();
        while let Some(id) = pending.pop_first() {
            if !visited.insert(id) {
                continue;
            }
            let interface = self.providers[&id].interface.clone();
            let mut edges = Vec::new();
            for name in &interface.needed {
                if self.system_needed.contains(name) {
                    continue;
                }
                if conflicting_unwind_prefixes
                    .iter()
                    .any(|&prefix| name.starts_with(prefix))
                {
                    return Err(error(
                        scoop_source::DiagnosticCode::E2307,
                        format!(
                            "native DSO dependency {name} conflicts with the selected unwind provider"
                        ),
                    ));
                }
                let child = if !name.contains('/')
                    && let Some(child) = names.get(name)
                {
                    *child
                } else {
                    let dependency = self.dependency(
                        &self.providers[&id],
                        name,
                        roots,
                        profile,
                        &mut native.observed_paths,
                    )?;
                    let NativeDependency {
                        file,
                        provider: DependencyProvider::Elf(child),
                    } = dependency
                    else {
                        return Err(error(
                            scoop_source::DiagnosticCode::E2305,
                            "ELF dependency resolved to a different object format",
                        ));
                    };
                    native.files.entry(child).or_insert(file);
                    self.insert(native, child, &mut names)?;
                    child
                };
                edges.push(ElfDependency {
                    name: name.clone(),
                    provider: child,
                });
                pending.insert(child);
            }
            self.edges.insert(id, edges);
        }
        Ok(())
    }

    fn insert(
        &mut self,
        native: &NativeInputs,
        id: NativeInputId,
        names: &mut BTreeMap<String, NativeInputId>,
    ) -> Result<(), LinkError> {
        let file = &native.files[&id];
        let NativeContent::ElfDynamic(interface) = &file.content else {
            return Err(error(
                scoop_source::DiagnosticCode::E2305,
                "ELF dependency resolved to a static input",
            ));
        };
        let name = match &interface.soname {
            Some(name) => name.clone(),
            None => file
                .locator
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| {
                    error(
                        scoop_source::DiagnosticCode::E2305,
                        "ELF library without SONAME requires a UTF-8 filename",
                    )
                })?
                .to_owned(),
        };
        if self.system_needed.contains(&name) {
            return Err(error(
                scoop_source::DiagnosticCode::E2306,
                format!("native ELF library {name} conflicts with the selected system library"),
            ));
        }
        if let Some(previous) = names.insert(name.clone(), id)
            && previous != id
        {
            return Err(error(
                scoop_source::DiagnosticCode::E2306,
                format!("conflicting ELF providers for SONAME {name}"),
            ));
        }
        self.providers.entry(id).or_insert_with(|| ElfProvider {
            name,
            locator: file.locator.clone(),
            interface: interface.clone(),
        });
        Ok(())
    }

    fn dependency(
        &self,
        provider: &ElfProvider,
        name: &str,
        roots: &[PathBuf],
        profile: &ValidatedFinalLinkProfile,
        observed: &mut Vec<PathBuf>,
    ) -> Result<NativeDependency, LinkError> {
        let parent = provider.locator.parent().ok_or_else(|| {
            error(
                scoop_source::DiagnosticCode::E2305,
                "ELF provider has no parent directory",
            )
        })?;
        let expand = |value: &str| {
            value
                .replace("${ORIGIN}", &parent.to_string_lossy())
                .replace("$ORIGIN", &parent.to_string_lossy())
        };
        let name_path = PathBuf::from(expand(name));
        let paths: BTreeSet<_> = if name_path.is_absolute() || name.contains('/') {
            BTreeSet::from([(0, name_path)])
        } else {
            std::iter::once(parent.to_owned())
                .chain(
                    provider
                        .interface
                        .runpaths
                        .iter()
                        .filter(|value| !value.is_empty())
                        .map(|value| PathBuf::from(expand(value))),
                )
                .chain(
                    self.paths
                        .iter()
                        .filter_map(|path| path.parent().map(PathBuf::from)),
                )
                .map(|root| (2, root.join(&name_path)))
                .chain(roots.iter().map(|root| (0, root.join(&name_path))))
                .chain(
                    profile
                        .default_library_roots()
                        .iter()
                        .map(|root| (1, root.join(&name_path))),
                )
                .collect()
        };
        let mut candidates = BTreeMap::new();
        let mut previous_priority = 0;
        for (priority, path) in &paths {
            if *priority != previous_priority && !candidates.is_empty() {
                break;
            }
            previous_priority = *priority;
            observed.push(path.clone());
            match std::fs::symlink_metadata(path) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(cause) => {
                    return Err(error(
                        scoop_source::DiagnosticCode::E2201,
                        format!("ELF dependency {}: {cause}", path.display()),
                    ));
                }
                Ok(_) => {}
            }
            let file = crate::native_input::locate::read(
                path,
                NativeFileKind::SharedObject,
                profile,
                false,
            )
            .map_err(|err| {
                error(
                    err.code(),
                    format!(
                        "ELF dependency {} for {}: {err}",
                        path.display(),
                        provider.name
                    ),
                )
            })?;
            let dependency = file.into_dependency(name)?;
            candidates.entry(dependency.file.id).or_insert(dependency);
        }
        if candidates.len() != 1 {
            return Err(error(
                scoop_source::DiagnosticCode::E2306,
                format!(
                    "ELF dependency {name} for {} has {} candidates in {paths:?}",
                    provider.name,
                    candidates.len()
                ),
            ));
        }
        candidates.into_values().next().ok_or_else(|| {
            error(
                scoop_source::DiagnosticCode::E2305,
                "ELF dependency disappeared",
            )
        })
    }

    pub fn project(
        &mut self,
        definitions: &BTreeMap<String, DefinitionOwner>,
    ) -> Result<(), LinkError> {
        let mut direct: BTreeSet<_> = self
            .bindings
            .values()
            .filter_map(|binding| match binding {
                ElfBinding::Shared { input, .. } => Some(*input),
                ElfBinding::System(_) => None,
            })
            .collect();
        let roots: Vec<_> = self
            .roots
            .iter()
            .copied()
            .filter(|id| direct.contains(id))
            .collect();
        // A bare dependency with the same load name can use the executable's
        // RUNPATH. Promoting a path or alias would request a different file.
        let closure = self.dependency_order(&roots);
        for id in &closure {
            for edge in &self.edges[id] {
                if !edge.name.contains('/') && edge.name == self.providers[&edge.provider].name {
                    direct.insert(edge.provider);
                }
            }
        }
        self.link_inputs = closure
            .iter()
            .copied()
            .filter(|id| direct.contains(id))
            .collect();
        // The loader searches all direct inputs before their dependencies.
        self.load_order = if closure.starts_with(&self.link_inputs) {
            closure
        } else {
            self.dependency_order(&self.link_inputs)
        };
        for (symbol, binding) in &self.bindings {
            if let ElfBinding::Shared { input, .. } = binding
                && let Some(actual) = self.load_order.iter().find(|id| {
                    self.providers[id]
                        .interface
                        .symbols
                        .find(symbol, None)
                        .is_some()
                })
                && actual != input
            {
                return Err(error(
                    scoop_source::DiagnosticCode::E2306,
                    format!(
                        "ELF native symbol {symbol} conflicts: {} is searched before required {}",
                        self.providers[actual].name, self.providers[input].name
                    ),
                ));
            }
        }
        for id in &self.load_order {
            let provider = &self.providers[id];
            for import in &provider.interface.symbols.imports {
                if import.version.is_none() && definitions.contains_key(&import.name) {
                    // The native linker only sees imports of direct inputs.
                    if !direct.contains(id) {
                        self.program_exports.insert(import.name.clone());
                    }
                    continue;
                }
                if import.weak || self.system_import(import) {
                    continue;
                }
                let dependency = import
                    .library
                    .as_ref()
                    .and_then(|name| self.edges[id].iter().find(|edge| &edge.name == name));
                if self.load_order.iter().any(|candidate| {
                    let provider = &self.providers[candidate];
                    import.library.as_ref().is_none_or(|name| match dependency {
                        Some(edge) => edge.provider == *candidate,
                        None => name == &provider.name,
                    }) && provider
                        .interface
                        .symbols
                        .find(&import.name, import.version.as_deref())
                        .is_some()
                }) {
                    continue;
                }
                return Err(error(
                    scoop_source::DiagnosticCode::E2308,
                    format!(
                        "unresolved ELF import {} version {:?} from {}",
                        import.name, import.version, provider.name
                    ),
                ));
            }
        }
        if !self.include_library_rpaths {
            return Ok(());
        }
        for id in &self.link_inputs {
            let provider = &self.providers[id];
            self.rpaths.insert(
                provider
                    .locator
                    .parent()
                    .ok_or_else(|| {
                        error(
                            scoop_source::DiagnosticCode::E2305,
                            "ELF library has no parent directory",
                        )
                    })?
                    .to_owned(),
            );
        }
        Ok(())
    }

    pub fn import_requirements(&mut self, binding: &ElfBinding) -> Vec<String> {
        let ElfBinding::Shared { input, .. } = binding else {
            return Vec::new();
        };
        let closure = self.dependency_order(&[*input]);
        let mut requirements = BTreeSet::new();
        for id in &closure {
            if !self.expanded.insert(*id) {
                continue;
            }
            for import in &self.providers[id].interface.symbols.imports {
                if import.weak || import.version.is_some() || self.system_import(import) {
                    continue;
                }
                if !closure.iter().any(|id| {
                    self.providers[id]
                        .interface
                        .symbols
                        .find(&import.name, None)
                        .is_some()
                }) {
                    requirements.insert(import.name.clone());
                }
            }
        }
        requirements.into_iter().collect()
    }

    fn dependency_order(&self, roots: &[NativeInputId]) -> Vec<NativeInputId> {
        let mut pending = std::collections::VecDeque::from(roots.to_vec());
        let mut seen = BTreeSet::new();
        let mut result = Vec::new();
        while let Some(id) = pending.pop_front() {
            if !seen.insert(id) {
                continue;
            }
            result.push(id);
            pending.extend(self.edges[&id].iter().map(|edge| edge.provider));
        }
        result
    }
}
