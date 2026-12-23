use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use scoop_manifest::{SwiftLibraryFormat, SwiftLinkage};
use scoop_toolchain::{NativeLibraryOutput, native_output::NativeCompanions, swift::SwiftProduct};

use super::{BuildFailure, BuildFailurePhase, BuildResult};

pub(super) fn companions(graph: &crate::BuildGraphOutcome) -> BuildResult<NativeCompanions> {
    let mut companions = NativeCompanions::default();
    let mut covered = BTreeSet::new();
    // A published companion already contains the native outputs of its entire closure.
    for node in graph.artifacts().iter().rev() {
        if node.origin() == crate::CompletedNodeOrigin::Prebuilt
            && !covered.contains(&node.cone())
            && companions
                .include(node.artifact_locator())
                .map_err(|e| BuildFailure::tool(e.code(), BuildFailurePhase::FinalLink, e))?
        {
            covered.extend(node.closure().dependency_first().iter().copied());
        }
    }
    Ok(companions)
}

pub(super) fn collect(graph: &crate::ResolvedBuildGraph) -> BuildResult<BTreeMap<String, PathBuf>> {
    let mut files = BTreeMap::new();
    for (name, file) in graph
        .dependency_first()
        .iter()
        .filter_map(|identity| graph.source_manifest(*identity))
        .flat_map(|manifest| manifest.static_libraries())
    {
        if let Some(previous) = files.insert(name.clone(), file.clone())
            && previous != *file
        {
            return Err(conflict(name, &previous, file));
        }
    }
    Ok(files)
}

pub(super) fn outputs(
    products: &[SwiftProduct],
    bundled: &BTreeMap<String, PathBuf>,
) -> BuildResult<Vec<NativeLibraryOutput>> {
    let mut outputs = SwiftProduct::outputs(products)
        .map_err(|e| BuildFailure::tool(e.code(), BuildFailurePhase::FinalLink, e))?;
    for (name, path) in bundled {
        if let Some(other) = outputs.iter().find(|output| &output.name == name) {
            return Err(conflict(name, &other.binary, path));
        }
        outputs.push(NativeLibraryOutput {
            name: name.clone(),
            linkage: SwiftLinkage::Static,
            format: SwiftLibraryFormat::Library,
            library: path.clone(),
            binary: path.clone(),
            resources: Vec::new(),
            dependencies: Vec::new(),
        });
    }
    Ok(outputs)
}

fn conflict(name: &str, first: &Path, second: &Path) -> Box<BuildFailure> {
    BuildFailure::tool(
        scoop_source::DiagnosticCode::E2306,
        BuildFailurePhase::FinalLink,
        format!(
            "conflicting explicit native outputs for {name}: {} and {}",
            first.display(),
            second.display()
        ),
    )
}
