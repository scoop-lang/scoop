//! Extend shared HIR records only for providers selected by the current output.

use scoop_identity::PendingIdentityValidation;
use scoop_lir as lir;
use scoop_mir as mir;

use super::*;
use crate::HirProductionValidatedCrossConeLayoutSections;
use crate::compile_sections::{decode_stage_section, with_compile_stage};

impl CompileDependencyClosure<'_> {
    fn selected_providers(
        &self,
        roots: impl IntoIterator<Item = ConeIdentity>,
    ) -> Result<Vec<bool>, Error> {
        let mut selected = vec![false; self.providers.len()];
        let mut pending = Vec::new();
        for root in roots {
            if root == self.current {
                continue;
            }
            pending.push(*self.positions.get(&root).ok_or_else(|| {
                semantic(
                    crate::CrossConeClosureGraphError::MissingDependencyArtifact {
                        dependent: self.current,
                        dependency: root,
                    },
                )
            })?);
        }
        while let Some(position) = pending.pop() {
            if !std::mem::replace(&mut selected[position], true) {
                pending.extend(&self.dependencies[position]);
            }
        }
        Ok(selected)
    }

    pub fn read_machine_dependencies(
        &self,
        roots: impl IntoIterator<Item = ConeIdentity>,
    ) -> Result<crate::ValidatedCrossConeArtifactClosure, Error> {
        let CompilationTarget::Native(target) = self.target else {
            return Err(Error::WrongBackend);
        };
        let selected = self.selected_providers(roots)?;
        let mut remap = BTreeMap::new();
        let mut artifacts = Vec::new();
        let mut dependencies = Vec::new();
        let mut aliases = Vec::new();
        for (position, provider) in self.providers.iter().enumerate() {
            if !selected[position] {
                continue;
            }
            let direct = self.dependencies[position]
                .iter()
                .map(|index| remap[index])
                .collect::<Vec<_>>();
            let artifact = read_machine(provider, position, &artifacts, &direct)?;
            remap.insert(position, artifacts.len());
            artifacts.push(artifact);
            dependencies.push(direct);
            aliases.push(Rc::clone(&provider.aliases));
        }
        let direct = self
            .direct
            .iter()
            .copied()
            .filter(|identity| selected[self.positions[identity]])
            .collect();
        let machine = crate::HirProductionValidatedCrossConeLayoutClosure::from_hir_dependencies(
            self.current,
            target,
            direct,
            artifacts,
            dependencies,
            aliases,
        )
        .read_machine_sections()
        .map_err(semantic)?
        .read_definition_data()
        .map_err(|source| {
            layout(LayoutError::Physical {
                source: Box::new(source),
            })
        })?;
        crate::cross_cone_closure::commit_artifact_data(machine, &mut self.session.borrow_mut())
    }
}

fn read_machine<'input>(
    provider: &HirDependency<'input>,
    slot: usize,
    artifacts: &[HirProductionValidatedCrossConeLayoutSections<'input>],
    direct: &[usize],
) -> Result<HirProductionValidatedCrossConeLayoutSections<'input>, Error> {
    let graph = ValidatedGraphArtifact {
        envelope: provider
            .graph
            .envelope
            .clone()
            .native()
            .map_err(|_| Error::WrongBackend)?,
    };
    let profile = crate::ArtifactCapabilityProfile::Native;
    let MirSections {
        foundation: mir_foundation,
        core: mir_core_production,
        ordinary: mir_cross_cone_bridge,
        types: mir_type_bridge,
    } = read_mir(provider, slot, profile)?;
    let lir_location = crate::MetadataLocation::Lir;
    let decode = || -> Result<_, crate::CompileSectionDecodeError> {
        with_compile_stage(&graph, profile, lir_location, |lir| {
            Ok((
                decode_stage_section::<lir::DecodedLirFoundation>(
                    lir,
                    lir_location,
                    crate::lir_identity_foundation_capability(),
                )?,
                decode_stage_section(lir, lir_location, crate::lir_cone_production_capability())?,
                decode_stage_section(
                    lir,
                    lir_location,
                    crate::lir_cross_cone_param_free_bridge_capability(),
                )?,
                decode_stage_section(
                    lir,
                    lir_location,
                    crate::lir_cross_cone_layout_abi_capability(),
                )?,
                graph.decode_layout_link_only_sections(lir),
            ))
        })
    };
    let (lir_foundation, lir_strong_production, lir_cross_cone_bridge, lir_layout_abi, link) =
        decode().map_err(|source| sections(slot, source))?;
    let link = link.map_err(|source| {
        layout(LayoutError::LinkSections {
            slot: Slot::Dependency(slot),
            source: Box::new(source),
        })
    })?;
    let identity = graph.identity();
    let identities = || -> Result<_, scoop_identity::IdentityValidationError> {
        let mut pending = PendingIdentityValidation::from_graph(provider.identities.clone());
        mir_foundation.register_identities(&mut pending)?;
        lir_foundation.register_identities(&mut pending)?;
        for &index in direct {
            pending.register_external_graph_authorities(&artifacts[index].identities)?;
        }
        mir_foundation.resolve_identities(&mut pending)?;
        lir_foundation.resolve_identities(&mut pending)?;
        pending.finish()
    };
    let mut identities = identities().map_err(|source| {
        semantic(crate::CrossConeClosureIdentityError::Artifact { identity, source })
    })?;
    let mir_foundation = canonical_mir(identity, mir_foundation, &mut identities)?;
    let lir_foundation = lir_foundation
        .validate(identity, &mut identities)
        .map_err(|source| {
            semantic(crate::CrossConeClosureFoundationError::Artifact {
                identity,
                source: Box::new(crate::StrongProfileFoundationError::LirStructure(source)),
            })
        })?;
    Ok(HirProductionValidatedCrossConeLayoutSections {
        graph,
        view: crate::link_decode::DecodedLayoutView::Link(Box::new(link)),
        identities,
        foundations: crate::strong_compile_decode::CanonicalFoundationSet {
            hir: Rc::clone(&provider.foundation),
            mir: Rc::new(mir_foundation),
            lir: lir::ConeLirFoundation::from_validated(lir_foundation),
        },
        hir_core_production: Rc::clone(&provider.core),
        hir_interface: Rc::clone(&provider.interface),
        hir_type_semantics: Rc::clone(&provider.types),
        mir_core_production,
        mir_cross_cone_bridge,
        mir_type_bridge,
        lir_strong_production,
        lir_cross_cone_bridge,
        lir_layout_abi,
    })
}

struct MirSections {
    foundation: mir::DecodedMirFoundation,
    core: mir::DecodedCoreBootstrapBridgeSectionV1,
    ordinary: mir::DecodedCrossConeMirBridgeSectionV1,
    types: mir::DecodedCrossConeMirTypeBridgeSectionV1,
}

fn read_mir(
    provider: &HirDependency<'_>,
    slot: usize,
    profile: crate::ArtifactCapabilityProfile,
) -> Result<MirSections, Error> {
    let mir_location = crate::MetadataLocation::Mir;
    with_compile_stage(&provider.graph, profile, mir_location, |mir| {
        Ok(MirSections {
            foundation: decode_stage_section::<mir::DecodedMirFoundation>(
                mir,
                mir_location,
                crate::mir_identity_foundation_capability(),
            )?,
            core: decode_stage_section(
                mir,
                mir_location,
                crate::mir_core_bootstrap_bridge_capability(),
            )?,
            ordinary: decode_stage_section(
                mir,
                mir_location,
                crate::mir_cross_cone_param_free_bridge_capability(),
            )?,
            types: decode_stage_section(
                mir,
                mir_location,
                crate::mir_cross_cone_type_bridge_capability(),
            )?,
        })
    })
    .map_err(|error| sections(slot, error))
}

mod wasm;
pub use wasm::WasmDependencies;

fn canonical_mir(
    identity: ConeIdentity,
    mir_foundation: mir::DecodedMirFoundation,
    identities: &mut ValidatedIdentityGraph,
) -> Result<mir::CanonicalMirFoundation, Error> {
    let mir_foundation = mir_foundation
        .validate(identities)
        .map_err(|source| {
            semantic(crate::CrossConeClosureFoundationError::Artifact {
                identity,
                source: Box::new(crate::StrongProfileFoundationError::MirStructure(source)),
            })
        })?
        .into_canonical();

    Ok(mir_foundation)
}
