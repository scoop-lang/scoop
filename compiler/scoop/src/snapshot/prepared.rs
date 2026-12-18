use std::collections::BTreeMap;

use scoop_manifest::{LoadedConeManifest, select_manifest_sources, select_single_file_source};

use super::staging::PreparedStaging;
use crate::discovery::{BuildContext, GraphNode};
use crate::graph::ResolvedGraphParts;
use crate::locator::{PrebuiltArtifactCandidate, PrebuiltArtifactProjection};
use crate::{ResolvedBuildGraph, ResolvedPairedScoopc};

mod documented_execution;
mod error;
mod model;
mod observation;
mod ordinary_execution;

pub use error::PrepareBuildGraphError;
pub use observation::{BuildDumpRequest, DumpScope};
pub use ordinary_execution::OrdinarySourceExecutionError;
pub(crate) use ordinary_execution::{PendingSourceExecution, PreparedSourceExecution};

pub use model::{
    ChildRequestPlanError, CompileCacheKeyError, ManifestSourceInput, PreparedArtifactCandidate,
    PreparedBuildGraph, PreparedNodeRepresentation, SelectedSource, SingleFileSourceInput,
};

use model::{
    NonEmptyPreparedArtifactCandidates, PreparedGraphNode, PreparedManifestSourceNode,
    PreparedPrebuiltArtifactNode, PreparedSingleFileNode,
};

impl ResolvedBuildGraph {
    /// Prepares the graph and actual input paths for compiler child execution.
    pub fn prepare(self) -> Result<PreparedBuildGraph, PrepareBuildGraphError> {
        Preparer::new(self.into_parts(), false).run()
    }

    pub(crate) fn prepare_frontend(self) -> Result<PreparedBuildGraph, PrepareBuildGraphError> {
        Preparer::new(self.into_parts(), true).run()
    }
}

struct Preparer {
    parts: ResolvedGraphParts,
    staging: PreparedStaging,
    compiler: ResolvedPairedScoopc,
    frontend: bool,
}

impl Preparer {
    fn new(parts: ResolvedGraphParts, frontend: bool) -> Self {
        let compiler = ResolvedPairedScoopc::resolve(&parts.context.compiler);
        let staging = PreparedStaging::new(&parts.context.cache_root);
        Self {
            parts,
            staging,
            compiler,
            frontend,
        }
    }

    fn run(mut self) -> Result<PreparedBuildGraph, PrepareBuildGraphError> {
        let mut nodes = BTreeMap::new();
        let mut swift = Vec::new();

        for (identity, node) in self.parts.nodes {
            let prepared = match node {
                GraphNode::ManifestSource(manifest) => {
                    scoop_toolchain::check_manifest_target(
                        manifest.parsed(),
                        self.parts.context.target.lir_target_selection(),
                    )
                    .map_err(PrepareBuildGraphError::Native)?;
                    if !self.frontend {
                        let context = &self.parts.context;
                        for library in manifest
                            .parsed()
                            .semantic()
                            .native()
                            .swift_libraries(context.target.id())
                        {
                            let request = scoop_toolchain::swift::SwiftBuildRequest::new(
                                manifest.input_root(),
                                library,
                                context
                                    .target
                                    .request()
                                    .map_err(PrepareBuildGraphError::Native)?,
                                context.optimization,
                                context.swift.clone(),
                                manifest.is_shared_source(),
                                context.cache_root.as_path(),
                            )
                            .map_err(PrepareBuildGraphError::Native)?;
                            swift.push((identity, request));
                        }
                    }
                    let purpose = if identity == self.parts.root {
                        self.parts.context.purpose
                    } else {
                        scoop_protocol::CompilationPurpose::Production
                    };
                    let snapshot = select_manifest_input(&manifest, &self.parts.context, purpose)?;
                    PreparedGraphNode::ManifestSource(Box::new(PreparedManifestSourceNode {
                        snapshot,
                        manifest,
                        dependencies: self
                            .parts
                            .source_inputs
                            .remove(&identity)
                            .expect("resolved source nodes retain their dependency projection"),
                    }))
                }
                GraphNode::Prebuilt(prebuilt) => {
                    PreparedGraphNode::PrebuiltArtifact(Box::new(PreparedPrebuiltArtifactNode {
                        coordinate: prebuilt.coordinate().clone(),
                        artifact_fingerprint: prebuilt.artifact_fingerprint(),
                        candidates: prepare_prebuilt_candidates(*prebuilt),
                    }))
                }
                GraphNode::SingleFile(locator) => {
                    let discovered = select_single_file_source(&locator)
                        .map_err(PrepareBuildGraphError::SingleFile)?;
                    let snapshot = SingleFileSourceInput { source: discovered };
                    let input_path = locator.resolved_path().to_path_buf();
                    PreparedGraphNode::SingleFile(Box::new(PreparedSingleFileNode {
                        snapshot,
                        input_path,
                        dependencies: self
                            .parts
                            .source_inputs
                            .remove(&identity)
                            .expect("resolved source nodes retain their dependency projection"),
                    }))
                }
            };
            nodes.insert(identity, prepared);
        }
        Ok(PreparedBuildGraph {
            swift,
            root: self.parts.root,
            nodes,
            edges: self.parts.edges,
            dependency_first: self.parts.dependency_first,
            root_kind: self.parts.root_kind,
            target_selection: self.parts.target_selection,
            context: self.parts.context,

            staging: self.staging,
            compiler: self.compiler,
            dumps: BTreeMap::new(),
        })
    }
}

fn select_manifest_input(
    manifest: &LoadedConeManifest,
    context: &BuildContext,
    purpose: scoop_protocol::CompilationPurpose,
) -> Result<ManifestSourceInput, PrepareBuildGraphError> {
    let discovered = match purpose {
        scoop_protocol::CompilationPurpose::Production => {
            select_manifest_sources(manifest, context.target.id())
        }
        scoop_protocol::CompilationPurpose::Test => {
            scoop_manifest::select_manifest_sources_for_tests(manifest, context.target.id())
        }
    }
    .map_err(PrepareBuildGraphError::SourceDiscovery)?;

    let coordinate = manifest.coordinate().clone();
    let identity = manifest.identity();
    let requested_kind = match purpose {
        scoop_protocol::CompilationPurpose::Production => {
            manifest.parsed().semantic().requested_kind()
        }
        scoop_protocol::CompilationPurpose::Test => scoop_identity::RequestedConeKind::Executable,
    };
    let test_config = (purpose == scoop_protocol::CompilationPurpose::Test)
        .then(|| manifest.parsed().tests().clone());
    let manifest_semantic = manifest.parsed().semantic().clone();
    let selection = context.target.lir_target_selection();
    let native_configuration =
        if selection.native().is_some() || manifest_semantic.native().has_inputs(selection.id()) {
            let tools = match selection {
                scoop_lir::CompilationTarget::Native(_) => None,
                scoop_lir::CompilationTarget::WasmGc(_) => Some(
                    scoop_toolchain::CToolchainOptions::from_request(
                        &context
                            .target
                            .request()
                            .map_err(PrepareBuildGraphError::Native)?,
                    )
                    .map_err(PrepareBuildGraphError::Native)?,
                ),
            };
            Some(
                scoop_toolchain::native_configuration_key(
                    manifest,
                    selection,
                    tools.as_ref(),
                    context.optimization,
                    context.sysroot.as_path(),
                    purpose,
                )
                .map_err(PrepareBuildGraphError::Native)?,
            )
        } else {
            None
        };
    Ok(ManifestSourceInput {
        identity,
        coordinate,
        requested_kind,
        manifest_semantic,
        test_config,
        native_configuration,
        manifest_locator: manifest.manifest_path().to_path_buf(),
        input_root: manifest.input_root().to_path_buf(),
        sources: discovered,
    })
}

fn prepare_prebuilt_candidates(
    prebuilt: PrebuiltArtifactProjection,
) -> NonEmptyPreparedArtifactCandidates {
    let (_, _, first, rest) = prebuilt.into_parts();
    NonEmptyPreparedArtifactCandidates {
        first: prepare_artifact_candidate(first),
        rest: rest.into_iter().map(prepare_artifact_candidate).collect(),
    }
}

fn prepare_artifact_candidate(candidate: PrebuiltArtifactCandidate) -> PreparedArtifactCandidate {
    PreparedArtifactCandidate {
        artifact: candidate.into_artifact(),
    }
}

#[cfg(test)]
mod tests;
