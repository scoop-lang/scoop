//! Resolve each declared generator as an independent host program.
use super::*;
use crate::{lockfile::LockedResolution, prepare::install, resolve::solving};
use scoop_source::DiagnosticCode;

pub type BuildDependencies = BTreeMap<Key, BTreeMap<String, ResolvedGenerator>>;

#[derive(Debug)]
pub struct ResolvedGenerator {
    pub requirement: Requirement,
    pub solution: Solution,
    pub inputs: BTreeMap<Key, PackageInput>,
    pub build_dependencies: BuildDependencies,
}

impl Catalog<'_> {
    pub(crate) fn resolve_build_dependencies(
        &mut self,
        solution: &Solution,
        resolution: &mut LockedResolution,
        previous: Option<&LockedResolution>,
        active: &mut Vec<(Key, Choice)>,
    ) -> PmResult<BuildDependencies> {
        let mut tools = BuildDependencies::new();
        for node in &mut resolution.nodes {
            if node.coordinate == ConeCoordinate::reserved_single_file() {
                continue;
            }
            let owner = Key::from_coordinate(&node.coordinate);
            let PackageInput::Source {
                build_requirements, ..
            } = self.input(&solution.packages[&owner])
            else {
                continue;
            };
            if build_requirements.is_empty() {
                continue;
            }
            let prior = previous.and_then(|graph| {
                graph
                    .nodes
                    .iter()
                    .find(|n| Key::from_coordinate(&n.coordinate) == owner)
            });
            for edge in build_requirements.clone() {
                let locked = prior.and_then(|n| {
                    n.build_dependencies
                        .values()
                        .find(|tool| Key::from_coordinate(&tool.root_coordinate) == edge.key)
                });
                let (name, graph, tool) =
                    self.resolve_generator(&edge, locked, active)
                        .map_err(|mut error| {
                            if error.origins.is_empty() {
                                error.origins.clone_from(&edge.origins);
                            }
                            error
                        })?;
                if node
                    .build_dependencies
                    .insert(name.clone(), graph)
                    .is_some()
                {
                    return Err(PmError::new(
                        DiagnosticCode::E2014,
                        format!("duplicate generator {name} in [build-dependencies] of {owner}"),
                    )
                    .at(edge.origins[0].clone()));
                }
                tools.entry(owner.clone()).or_default().insert(name, tool);
            }
        }
        Ok(tools)
    }

    fn resolve_generator(
        &mut self,
        edge: &Requirement,
        previous: Option<&LockedResolution>,
        active: &mut Vec<(Key, Choice)>,
    ) -> PmResult<(String, LockedResolution, ResolvedGenerator)> {
        let triple = scoop_toolchain::host_target_triple()
            .map_err(|e| PmError::new(e.code(), e.to_string()))?;
        let target = scoop_toolchain::select_compilation_target(triple)
            .map_err(|e| PmError::new(e.code(), e.to_string()))?;
        let previous = previous.filter(|r| r.target == triple);
        let mut policy = ResolvePolicy {
            locked: previous
                .into_iter()
                .flat_map(|g| &g.nodes)
                .map(|node| (Key::from_coordinate(&node.coordinate), node.clone()))
                .collect(),
            strict: self.policy.strict,
            update: self.policy.update.clone(),
            precise: self.policy.precise.clone(),
        };
        // Cross-target library paths and profile overrides do not describe host programs.
        let options = CatalogOptions {
            target,
            system_library_root: None,
            artifact_roots: Vec::new(),
            rebuild_cones: BTreeSet::new(),
            require_native: !self.options.local_sources_only,
            ..self.options.clone()
        };
        let mut host = Catalog::standalone(self.cache, &policy, options, self.http.progress);
        host.overlays = self.overlays.clone();
        host.overrides.clone_from(&self.overrides);
        let solution = host.solve_executable(edge, &mut policy)?;
        let root = &solution.packages[&solution.root];
        let id = (root.key(), root.choice());
        if active.contains(&id) {
            return Err(PmError::new(
                DiagnosticCode::E2110,
                format!("cycle in [build-dependencies] at {}", root.coordinate),
            ));
        }
        host.materialize(&solution)?;
        let name = install::entries(host.input(root))?
            .generator
            .filter(|name| scoop_toolchain::valid_tool_name(name))
            .ok_or_else(|| {
                PmError::new(
                    DiagnosticCode::E2014,
                    format!(
                        "build dependency {} must declare a valid [tool.install].generator",
                        root.coordinate
                    ),
                )
            })?;
        let mut graph = solution.lock(".".into(), Purpose::Production, triple.into())?;
        if let SourceRequest::Git { source, .. } = &edge.source {
            for node in &mut graph.nodes {
                if node.coordinate == root.coordinate
                    && let LockedSource::Git { references, .. } = &mut node.source
                {
                    references.push(reference_key(&source.reference));
                }
            }
        }
        active.push(id);
        let build_dependencies =
            host.resolve_build_dependencies(&solution, &mut graph, previous, active)?;
        active.pop();
        let inputs = solution
            .packages
            .iter()
            .map(|(key, candidate)| (key.clone(), host.input(candidate).clone()))
            .collect();
        self.inputs.extend(host.inputs);
        self.missing_inputs.extend(host.missing_inputs);
        Ok((
            name,
            graph,
            ResolvedGenerator {
                requirement: edge.clone(),
                solution,
                inputs,
                build_dependencies,
            },
        ))
    }

    fn solve_executable(
        &mut self,
        edge: &Requirement,
        policy: &mut ResolvePolicy,
    ) -> PmResult<Solution> {
        let mut candidates = self.candidates(edge)?;
        candidates.retain(|c| {
            c.key() == edge.key
                && c.kind == RequestedConeKind::Executable
                && policy.permitted(c)
                && edge.versions.iter().all(|v| v.matches(&c.choice().version))
        });
        if candidates.is_empty() && self.can_refresh_index(&edge.key) && !policy.strict {
            policy
                .update
                .get_or_insert_with(Vec::new)
                .push(edge.key.clone());
            self.update_policy(policy);
            return self.solve_executable(edge, policy);
        }
        candidates.sort_by(|a, b| {
            let prefer = |c: &Candidate| !policy.updating(&edge.key) && policy.is_locked(c);
            prefer(b)
                .cmp(&prefer(a))
                .then_with(|| a.choice().preference(&b.choice()))
        });
        let mut failure = None;
        for root in candidates {
            match solving::solve(root, policy, self) {
                Ok(solution) => return Ok(solution),
                Err(error) if !error.resolution_conflicts.is_empty() => failure = Some(error),
                Err(error) => return Err(error),
            }
        }
        Err(failure.unwrap_or_else(|| {
            PmError::new(
                if policy.strict {
                    DiagnosticCode::E2111
                } else {
                    DiagnosticCode::E2110
                },
                format!(
                    "no matching executable build dependency {} for {} from {}",
                    edge.key,
                    self.options.target.canonical_triple(),
                    edge.source
                ),
            )
        }))
    }
}
