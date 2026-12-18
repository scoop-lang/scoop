use super::*;
use crate::{DecodedMachineLinkSections, ValidatedGraphArtifact};

pub fn read_program_link_closure(
    root: &crate::ArtifactFile,
    dependencies: &[&crate::ArtifactFile],
    selection: lir::ValidatedLirTargetSelection,
) -> Result<ProgramLinkClosure, ProgramLinkReadError> {
    let graph = super::graph::read(
        root,
        dependencies,
        selection,
        crate::DecodedSlibEnvelope::native,
    )?;
    let mut files = std::collections::BTreeMap::new();
    for file in std::iter::once(root).chain(dependencies.iter().copied()) {
        let identity = file
            .directory()
            .map_err(|cause| error(crate::SlibDiagnostic::code(&cause), cause))?
            .manifest
            .cone()
            .identity();
        files.entry(identity).or_insert(file);
    }
    let mut artifacts = Vec::with_capacity(graph.dependency_first.len());
    let mut symbols = Vec::with_capacity(graph.dependency_first.len());
    for (position, input) in graph.dependency_first.into_iter().enumerate() {
        let identity = input.identity();
        let coordinate = input.coordinate().clone();
        let (artifact, symbol) = read_artifact(
            input,
            (*files[&identity]).clone(),
            &artifacts,
            &graph.dependency_positions[position],
            selection,
        )
        .map_err(|err| err.context(identity, &coordinate))?;
        artifacts.push(artifact);
        symbols.push(symbol);
    }
    let odr = crate::merge_cross_cone_odr_definitions(artifacts.iter().zip(&symbols).map(
        |(artifact, symbols)| {
            (
                &artifact.identities,
                symbols.defined_symbols(),
                symbols.odr_members(),
                artifact.manifest.direct_dependencies(),
            )
        },
    ))
    .map_err(|cause| error(scoop_source::DiagnosticCode::E2412, cause))?;
    Ok(ProgramLinkClosure {
        root: graph.current,
        artifacts,
        symbols,
        odr,
    })
}

fn read_artifact(
    graph: ValidatedGraphArtifact<'_>,
    source: crate::ArtifactFile,
    previous: &[ProgramLinkArtifact],
    direct: &[usize],
    selection: lir::ValidatedLirTargetSelection,
) -> Result<(ProgramLinkArtifact, ProgramLinkData), ProgramLinkReadError> {
    let DecodedMachineLinkSections {
        mut graph,
        hir_keys,
        mir_keys,
        foundation,
        production,
        layout,
        link,
    } = graph
        .decode_machine_link_sections()
        .map_err(super::error::section)?;
    let dependencies = direct
        .iter()
        .map(|&index| &previous[index])
        .collect::<Vec<_>>();
    let mut identities = crate::compile_decode::read_foundation_identity_graph(
        &mut graph,
        &hir_keys,
        &mir_keys,
        &foundation,
        dependencies.iter().map(|dependency| &dependency.identities),
        scoop_identity::PendingIdentityValidation::for_link(),
    )
    .map_err(|cause| error(scoop_source::DiagnosticCode::E2405, cause))?;
    let foundation = foundation
        .read_link(graph.identity(), &mut identities)
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2405, cause))?;
    let production = production
        .read_link(&foundation, &mut identities)
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2409, cause))?;
    let native_values = layout
        .read_link_values(&mut identities)
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2408, cause))?;
    let symbols = ProgramLinkData::read(
        &link,
        graph.envelope.manifest(),
        &mut identities,
        &foundation,
        selection,
    )
    .map_err(|cause| error(scoop_source::DiagnosticCode::E2409, cause))?;
    let native_objects = super::native::read(&graph)?;
    Ok((
        ProgramLinkArtifact {
            manifest: graph.envelope.into_manifest(),
            source,
            identities,
            native_cxx: foundation.native_cxx(),
            production,
            native_values,
            native_objects,
        },
        symbols,
    ))
}

/// The same ordered closure as the native link, with only the Wasm interface
/// and relocatable members read from each file. No source or MIR decoding.
pub struct WasmProgram {
    pub requirements: Vec<(
        scoop_identity::ConeCoordinate,
        lir::CanonicalNativeExternalRequirementSurfaceV1<lir::wasm::GcTarget>,
    )>,
    pub objects: Vec<crate::NativeLinkObject>,
    pub members: Vec<lir::wasm::Members>,
    pub entry: lir::wasm::Entry<lir::wasm::BodyRef>,
}

pub fn read_wasm_program(
    root: &crate::ArtifactFile,
    dependencies: &[&crate::ArtifactFile],
    target: lir::wasm::GcTarget,
) -> Result<WasmProgram, ProgramLinkReadError> {
    use scoop_source::DiagnosticCode;
    let graph = super::graph::read(root, dependencies, target, crate::DecodedSlibEnvelope::wasm)?;
    let mut members = Vec::with_capacity(graph.dependency_first.len());
    let mut entry = None;
    let mut requirements = vec![];
    let mut objects = vec![];
    for node in graph.dependency_first {
        let current = node.identity() == graph.current;
        if current && node.kind() != crate::ConeKind::Executable {
            return Err(error(
                DiagnosticCode::E2001,
                "Wasm GC requires an executable root",
            ));
        }
        let (member, native) = node.envelope.wasm_members().map_err(|cause| {
            error(DiagnosticCode::E2409, cause).context(node.identity(), node.coordinate())
        })?;
        if member.interface.entry.is_some() != current {
            return Err(
                error(DiagnosticCode::E2409, "Wasm entry disagrees with Cone kind")
                    .context(node.identity(), node.coordinate()),
            );
        }
        if current {
            entry = member.interface.entry;
        }
        requirements.push((node.coordinate().clone(), native));
        objects.extend(super::native::read(&node)?);
        members.push(member);
    }
    Ok(WasmProgram {
        objects,
        requirements,
        members,
        entry: entry.ok_or_else(|| error(DiagnosticCode::E2409, "missing Wasm main"))?,
    })
}
