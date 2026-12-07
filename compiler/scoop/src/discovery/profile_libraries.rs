//! Substitute requested library implementations in the application's exact dependency graph.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use scoop_process::CommandExt;
use scoop_protocol::package::ExpandedConeInputV1;

use super::*;

impl BuildContext {
    pub(super) fn library_lookup_root(
        &self,
        coordinate: &ConeCoordinate,
    ) -> Result<&Path, BuildGraphDiscoveryError> {
        if self.profile_libraries.as_ref().is_some_and(|selection| {
            selection
                .cones
                .contains(&DependencyCoordinateKey::from_coordinate(coordinate))
        }) {
            scoop_toolchain::rebuilt_library_lookup_root(
                &self.system_library_root,
                coordinate.name(),
            )
            .map_err(|e| {
                error(format!(
                    "cannot locate {coordinate} under {}: {e}",
                    self.system_library_root.display()
                ))
            })
        } else {
            Ok(&self.system_library_root)
        }
    }
}

impl DiscoveredBuildGraph {
    pub(super) fn select_profile_libraries(&mut self) -> Result<(), BuildGraphDiscoveryError> {
        let Some(libraries) = &self.context.profile_libraries else {
            return Ok(());
        };
        for key in &libraries.cones {
            let (&identity, node) = self
                .nodes
                .iter()
                .find(|(_, node)| {
                    &DependencyCoordinateKey::from_coordinate(node.coordinate()) == key
                })
                .ok_or_else(|| {
                    error(format!(
                        "--rebuild-cone {key} is absent from the resolved application graph"
                    ))
                })?;
            if identity == self.root {
                return Err(error(format!(
                    "--rebuild-cone {key} selects the application root; select a library dependency"
                )));
            }
            let GraphNode::Prebuilt(prebuilt) = node else {
                continue;
            };
            let coordinate = prebuilt.coordinate();
            let dependencies: Vec<_> = self
                .edges
                .values()
                .filter(|edge| edge.dependent() == identity)
                .map(|edge| edge.coordinate().clone())
                .collect();
            let mut directories = Vec::new();
            for root in &self.context.artifact_search_roots {
                directories.push(root.as_path().join(coordinate.name()));
                directories.push(root.as_path().to_owned());
            }
            directories.push(
                self.context
                    .sysroot
                    .as_path()
                    .join("src")
                    .join(coordinate.name()),
            );
            let mut seen = BTreeSet::new();
            let mut source = None;
            for directory in directories {
                if !seen.insert(directory.clone()) {
                    continue;
                }
                let manifest = directory.join("Cone.toml");
                if !manifest
                    .try_exists()
                    .map_err(|e| error(format!("{}: {e}", manifest.display())))?
                {
                    continue;
                }
                if let Some(config) = bind_library(
                    &libraries.package_manager,
                    &directory,
                    coordinate,
                    self.context.target.canonical_triple(),
                    &dependencies,
                )? {
                    source = Some(package::source_node(config, true)?);
                    break;
                }
            }
            let source = source.ok_or_else(|| error(format!("--rebuild-cone {key} requires matching library source for {coordinate}; supply its source directory with --cone-path or install it under sysroot/src")))?;
            for coordinate in dependencies {
                let dependency = coordinate
                    .identity()
                    .map_err(BuildGraphDiscoveryError::Identity)?;
                let (origin, expected) = package::edge_origin(identity, &source, &coordinate)?;
                self.edges.insert(
                    (identity, dependency),
                    DiscoveredDependencyEdge::new(
                        identity, dependency, coordinate, origin, expected,
                    ),
                );
            }
            self.nodes.insert(identity, source);
        }
        Ok(())
    }
}

fn bind_library(
    program: &Path,
    directory: &Path,
    coordinate: &ConeCoordinate,
    target: &str,
    dependencies: &[ConeCoordinate],
) -> Result<Option<ExpandedConeInputV1>, BuildGraphDiscoveryError> {
    let mut command = Command::new(program);
    command
        .arg("bind-library")
        .arg(directory)
        .arg("--coordinate")
        .arg(coordinate.to_string())
        .arg("--target")
        .arg(target);
    for dependency in dependencies {
        command.arg("--dependency").arg(dependency.to_string());
    }
    let output = command
        .scoop_output()
        .map_err(|e| error(format!("{}: {e}", program.display())))?;
    if !output.status.success() {
        return Err(error(format!(
            "cannot bind {coordinate} from {}: {}",
            directory.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    serde_json::from_slice(&output.stdout).map_err(|e| {
        error(format!(
            "invalid package manager response for {coordinate}: {e}"
        ))
    })
}

fn error(message: String) -> BuildGraphDiscoveryError {
    BuildGraphDiscoveryError::ProfileLibrary(message)
}
