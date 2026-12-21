use super::*;
use crate::cross_cone_closure::graph_validation::{
    CrossConeClosureArtifact, ValidatedCrossConeClosureGraph, validate_artifact_graph,
};
use crate::{ConeKind, DependencyRecord, ValidatedGraphArtifact};
use scoop_identity::ConeCoordinate;
use std::collections::BTreeMap;

pub(super) fn read<'a, T: Copy + Eq + Into<lir::CompilationTarget>>(
    root: &'a crate::ArtifactFile,
    dependencies: &[&'a crate::ArtifactFile],
    target: T,
    select: impl Fn(
        crate::DecodedSlibEnvelope<'a, lir::CompilationTarget>,
    ) -> Result<crate::DecodedSlibEnvelope<'a, T>, crate::SlibReadError>,
) -> Result<ValidatedCrossConeClosureGraph<ValidatedGraphArtifact<'a, T>>, ProgramLinkReadError> {
    let decode = |input: &'a crate::ArtifactFile| {
        crate::DecodedSlibEnvelope::from_artifact(input)
            .and_then(&select)
            .map_err(|cause| error(crate::SlibDiagnostic::code(&cause), cause))?
            .validate_graph()
            .map_err(|cause| error(crate::SlibDiagnostic::code(&cause), cause))
    };
    let root = decode(root)?;
    let root_identity = root.identity();
    if !matches!(
        root.kind(),
        ConeKind::Executable | ConeKind::NativeApp | ConeKind::DynamicLibrary
    ) {
        return Err(error(
            scoop_source::DiagnosticCode::E2001,
            "program root must be an executable, dynamic-library or native-app Cone",
        )
        .at(root_identity, "manifest:cone.kind"));
    }
    let mut by_identity = BTreeMap::new();
    for bytes in dependencies {
        let artifact = decode(bytes)?;
        if artifact.identity() == root.identity() {
            if artifact.artifact_fingerprint() != root.artifact_fingerprint() {
                return Err(error(
                    scoop_source::DiagnosticCode::E2412,
                    "root Cone has conflicting artifact contents",
                )
                .at(root_identity, "manifest:cone.identity"));
            }
            continue;
        }
        match by_identity.entry(artifact.identity()) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(artifact);
            }
            std::collections::btree_map::Entry::Occupied(entry) => {
                if entry.get().artifact_fingerprint() != artifact.artifact_fingerprint() {
                    return Err(error(
                        scoop_source::DiagnosticCode::E2412,
                        format!(
                            "Cone {} has conflicting artifact contents",
                            artifact.coordinate()
                        ),
                    )
                    .at(artifact.identity(), "manifest:cone.identity"));
                }
            }
        }
    }
    let mut pending = by_identity
        .into_values()
        .map(|artifact| {
            let coordinate = artifact.coordinate();
            let key = (
                coordinate.group().to_owned(),
                coordinate.name().to_owned(),
                coordinate.version().to_owned(),
            );
            (key, artifact)
        })
        .collect::<BTreeMap<_, _>>();
    let mut ready = std::collections::BTreeSet::new();
    let mut ordered = Vec::with_capacity(pending.len());
    while !pending.is_empty() {
        let key = pending
            .iter()
            .find(|(_, artifact)| {
                artifact
                    .direct_dependencies()
                    .iter()
                    .all(|dependency| ready.contains(&dependency.identity()))
            })
            .map(|(key, _)| key.clone())
            .ok_or_else(|| {
                error(
                    scoop_source::DiagnosticCode::E2107,
                    "dependency graph has a cycle or a missing provider",
                )
                .at(root_identity, "manifest:direct_dependencies")
            })?;
        let artifact = pending.remove(&key).expect("selected pending artifact");
        ready.insert(artifact.identity());
        ordered.push(artifact);
    }
    validate_artifact_graph(
        root.identity(),
        target,
        root.direct_dependencies()
            .iter()
            .map(DependencyRecord::identity)
            .collect(),
        ordered,
        Some(root),
    )
    .map_err(|source| super::error::graph(source, root_identity))
}

impl<T: Copy + Eq + Into<lir::CompilationTarget>> CrossConeClosureArtifact
    for ValidatedGraphArtifact<'_, T>
{
    type Target = T;
    fn coordinate(&self) -> &ConeCoordinate {
        self.coordinate()
    }
    fn identity(&self) -> ConeIdentity {
        self.identity()
    }
    fn kind(&self) -> ConeKind {
        self.kind()
    }
    fn target_selection(&self) -> T {
        self.target_selection()
    }
    fn direct_dependencies(&self) -> &[DependencyRecord] {
        self.direct_dependencies()
    }
    fn dependency_record(&self) -> DependencyRecord {
        let semantic = self.envelope.manifest().semantic_fingerprints();
        DependencyRecord::from_validated(
            self.coordinate().clone(),
            self.identity(),
            semantic.hir(),
            semantic.mir(),
            semantic.lir(),
        )
    }
}
