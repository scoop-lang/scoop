use std::collections::{BTreeMap, BTreeSet};

use scoop_manifest::{ConeRelativePath, DependencyCoordinateKey};

use super::*;
use crate::{PmError, PmResult};

impl Lockfile {
    pub fn validate(&self) -> PmResult<()> {
        if self.format != LOCK_FORMAT {
            return Err(PmError::new(
                scoop_source::DiagnosticCode::E2113,
                format!("unsupported Cone.lock format {}", self.format),
            ));
        }
        let mut keys = BTreeSet::new();
        for resolution in &self.resolutions {
            if !keys.insert((&resolution.root, resolution.purpose, &resolution.target)) {
                return Err(PmError::new(
                    scoop_source::DiagnosticCode::E2113,
                    format!(
                        "duplicate lock resolution for {} / {} / {}",
                        resolution.root, resolution.purpose, resolution.target
                    ),
                ));
            }
            resolution.validate()?;
        }
        Ok(())
    }
}

impl LockedResolution {
    pub fn all_nodes(&self) -> impl Iterator<Item = &LockedNode> {
        let mut pending: Vec<_> = self.nodes.iter().collect();
        std::iter::from_fn(move || {
            let node = pending.pop()?;
            for graph in node.build_dependencies.values() {
                pending.extend(&graph.nodes);
            }
            Some(node)
        })
    }

    pub fn validate(&self) -> PmResult<()> {
        if ConeRelativePath::new(&self.root)
            .map_err(|message| PmError::new(scoop_source::DiagnosticCode::E2113, message))?
            .as_str()
            != self.root
        {
            return Err(PmError::new(
                scoop_source::DiagnosticCode::E2113,
                "locked root must be a normalized workspace-relative path",
            ));
        }
        if !scoop_toolchain::SOURCE_TARGETS
            .iter()
            .any(|target| target.triple == self.target)
        {
            return Err(PmError::new(
                scoop_source::DiagnosticCode::E2113,
                format!("unknown lock target {:?}", self.target),
            ));
        }
        let mut nodes = BTreeMap::new();
        let mut keys = BTreeSet::new();
        for node in &self.nodes {
            let key = DependencyCoordinateKey::from_coordinate(&node.coordinate);
            if !keys.insert(key.clone()) {
                return Err(PmError::new(
                    scoop_source::DiagnosticCode::E2113,
                    format!("lock resolution has more than one node for {key}"),
                ));
            }
            if node.coordinate != self.root_coordinate && node.kind != RequestedConeKind::Library {
                return Err(PmError::new(
                    scoop_source::DiagnosticCode::E2113,
                    format!("locked dependency {} must be a library", node.coordinate),
                ));
            }
            if !node.test_dependencies.is_empty()
                && (node.coordinate != self.root_coordinate || self.purpose != Purpose::Test)
            {
                return Err(PmError::new(
                    scoop_source::DiagnosticCode::E2113,
                    format!(
                        "test dependencies are only allowed on a Test root: {}",
                        node.coordinate
                    ),
                ));
            }
            for (name, tool) in &node.build_dependencies {
                if !scoop_toolchain::valid_tool_name(name)
                    || tool.purpose != Purpose::Production
                    || !tool.nodes.iter().any(|n| {
                        n.coordinate == tool.root_coordinate
                            && n.kind == RequestedConeKind::Executable
                    })
                {
                    return Err(PmError::new(
                        scoop_source::DiagnosticCode::E2113,
                        format!("invalid locked generator {name} for {}", node.coordinate),
                    ));
                }
                tool.validate()?;
            }
            node.source.validate(&node.coordinate)?;
            nodes.insert(node.coordinate.to_string(), node);
        }
        let root = self.root_coordinate.to_string();
        if !nodes.contains_key(&root) {
            return Err(PmError::new(
                scoop_source::DiagnosticCode::E2113,
                format!("lock resolution is missing root {root}"),
            ));
        }
        for node in &self.nodes {
            let mut edges = BTreeSet::new();
            for edge in node.dependencies.iter().chain(&node.test_dependencies) {
                let edge = edge.to_string();
                if !nodes.contains_key(&edge) || !edges.insert(edge.clone()) {
                    return Err(PmError::new(
                        scoop_source::DiagnosticCode::E2113,
                        format!(
                            "{} has missing or duplicate locked dependency {edge}",
                            node.coordinate
                        ),
                    ));
                }
            }
            let core = ConeCoordinate::reserved_core();
            if node.coordinate != core && !node.dependencies.contains(&core) {
                return Err(PmError::new(
                    scoop_source::DiagnosticCode::E2113,
                    format!("{} is missing the implicit core edge", node.coordinate),
                ));
            }
        }
        // An explicit stack keeps ordinary long dependency chains off the call stack.
        let mut active = BTreeSet::new();
        let mut done = BTreeSet::new();
        let mut stack = vec![(root, false)];
        while let Some((coordinate, leaving)) = stack.pop() {
            if leaving {
                active.remove(&coordinate);
                done.insert(coordinate);
            } else if !done.contains(&coordinate) {
                if !active.insert(coordinate.clone()) {
                    return Err(PmError::new(
                        scoop_source::DiagnosticCode::E2113,
                        format!("cycle in locked dependency graph at {coordinate}"),
                    ));
                }
                stack.push((coordinate.clone(), true));
                for edge in nodes[&coordinate]
                    .dependencies
                    .iter()
                    .chain(&nodes[&coordinate].test_dependencies)
                    .rev()
                {
                    stack.push((edge.to_string(), false));
                }
            }
        }
        if done.len() != nodes.len() {
            return Err(PmError::new(
                scoop_source::DiagnosticCode::E2113,
                "lock resolution contains unreachable nodes",
            ));
        }
        Ok(())
    }

    pub(crate) fn canonicalize(&mut self) {
        self.nodes
            .sort_by_cached_key(|node| node.coordinate.to_string());
        for node in &mut self.nodes {
            if let LockedSource::Git { references, .. } = &mut node.source {
                references.sort();
            }
            node.dependencies.sort_by_cached_key(ToString::to_string);
            node.test_dependencies
                .sort_by_cached_key(ToString::to_string);
        }
    }
}

impl LockedSource {
    fn validate(&self, coordinate: &ConeCoordinate) -> PmResult<()> {
        let invalid = |message: &str| {
            PmError::new(
                scoop_source::DiagnosticCode::E2113,
                format!("invalid locked source for {coordinate}: {message}"),
            )
        };
        match self {
            Self::Path { path } | Self::Artifact { path } => {
                if path.is_empty() || path.contains('\0') {
                    return Err(invalid("empty path or NUL in path"));
                }
            }
            Self::Git {
                git,
                commit,
                subdir,
                references,
            } => {
                if git.is_empty()
                    || git.contains('\0')
                    || commit.is_empty()
                    || !commit
                        .bytes()
                        .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
                {
                    return Err(invalid(
                        "Git repository and full hexadecimal commit are required",
                    ));
                }
                if ConeRelativePath::new(subdir)
                    .map_err(|message| PmError::new(scoop_source::DiagnosticCode::E2113, message))?
                    .as_str()
                    != subdir
                {
                    return Err(invalid("Git subdir must be normalized"));
                }
                let mut unique = BTreeSet::new();
                for reference in references {
                    let valid = reference == "default"
                        || ["branch:", "tag:", "rev:"].iter().any(|prefix| {
                            reference
                                .strip_prefix(prefix)
                                .is_some_and(|value| !value.is_empty())
                        });
                    if !valid || reference.contains('\0') || !unique.insert(reference) {
                        return Err(invalid(
                            "Git references must contain distinct declared selectors",
                        ));
                    }
                }
            }
            Self::Registry {
                registry,
                archive,
                sha256,
                native,
            } => {
                crate::sources::registry::validate_archive(registry, archive, sha256)
                    .map_err(|reason| invalid(&reason))?;
                if let Some(native) = native {
                    crate::sources::registry::validate_archive(
                        registry,
                        &native.archive,
                        &native.sha256,
                    )
                    .map_err(|reason| invalid(&reason))?;
                }
            }
            Self::Sysroot { name } => {
                if coordinate.name() != name {
                    return Err(invalid("sysroot name must match the package coordinate"));
                }
            }
        }
        Ok(())
    }
}
