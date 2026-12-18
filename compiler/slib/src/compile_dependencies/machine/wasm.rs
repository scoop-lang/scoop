//! Read only the selected providers' MIR declarations and Wasm interfaces.
//! Code members stay in their archives until the final link.
use super::*;
use crate::dependency_reachability::transitive_positions;
use crate::layout_compile_closure::{MirTables, resolve_mir_exports};

pub struct WasmDependencies {
    current: ConeIdentity,
    providers: Vec<Provider>,
    libraries: Vec<lir::wasm::Library>,
}

struct Provider {
    foundation: mir::CanonicalMirFoundation,
    identities: ValidatedIdentityGraph,
    ordinary: mir::CrossConeMirBridgeSectionV1,
    bridge: mir::DependencyResolvedCrossConeMirTypeBridgeSectionV1,
    units: Vec<mir::MirTypeBridgeInitializationUnitV1>,
}

impl WasmDependencies {
    pub fn libraries(&self) -> &[lir::wasm::Library] {
        &self.libraries
    }

    pub fn symbol_sources(
        &self,
    ) -> impl Iterator<
        Item = (
            &lir::wasm::Library,
            &mir::CanonicalMirFoundation,
            &ValidatedIdentityGraph,
        ),
    > {
        self.libraries
            .iter()
            .zip(&self.providers)
            .map(|(library, provider)| (library, &provider.foundation, &provider.identities))
    }

    pub fn mir_imports(&self) -> crate::MirImports<'_> {
        crate::MirImports::new(
            self.current,
            self.providers.iter().map(|p| crate::MirProvider {
                identities: &p.identities,
                ordinary: &p.ordinary,
                bridge: &p.bridge,
                units: &p.units,
            }),
        )
    }
}

impl CompileDependencyClosure<'_> {
    pub fn read_wasm_dependencies(
        &self,
        roots: impl IntoIterator<Item = ConeIdentity>,
    ) -> Result<WasmDependencies, Error> {
        let CompilationTarget::WasmGc(target) = self.target else {
            return Err(Error::WrongBackend);
        };
        let selected = self.selected_providers(roots)?;
        let mut positions = vec![0; selected.len()];
        let mut providers: Vec<Provider> = Vec::new();
        let mut libraries = Vec::new();
        let profile = crate::ArtifactCapabilityProfile::WasmGc;
        for (slot, input) in self.providers.iter().enumerate() {
            if !selected[slot] {
                continue;
            }
            let provider = input.graph.identity();
            let sections_mir = read_mir(input, slot, profile)?;
            let mut identities = (|| -> Result<_, scoop_identity::IdentityValidationError> {
                let mut pending = PendingIdentityValidation::from_graph(input.identities.clone());
                sections_mir.foundation.register_identities(&mut pending)?;
                for &i in &self.dependencies[slot] {
                    pending
                        .register_external_graph_authorities(&providers[positions[i]].identities)?;
                }
                sections_mir.foundation.resolve_identities(&mut pending)?;
                pending.finish()
            })()
            .map_err(|source| {
                semantic(crate::CrossConeClosureIdentityError::Artifact {
                    identity: provider,
                    source,
                })
            })?;
            let foundation = canonical_mir(provider, sections_mir.foundation, &mut identities)?;
            let resolve = || -> Result<_, crate::SharedMirReadError> {
                let (core, ordinary) = crate::layout_compile_decode::resolve_mir_bridges(
                    provider,
                    sections_mir.core,
                    sections_mir.ordinary,
                    &mut identities,
                    &foundation,
                )?;
                let reachable = transitive_positions(slot, &self.dependencies)?;
                let tables = reachable.into_iter().map(|i| {
                    let input = &providers[positions[i]];
                    let exports = input.bridge.exports();
                    MirTables {
                        ordinary: &input.ordinary,
                        types: exports.types(),
                        callables: exports.callables(),
                        dispatch: exports.dispatch(),
                    }
                });
                let exports = resolve_mir_exports(
                    provider,
                    sections_mir.types,
                    &foundation,
                    &ordinary,
                    &mut identities,
                    tables,
                )?;
                let units =
                    mir::read_initialization_units(core.strong_callable_bridges(), &identities)?;
                let bridge = exports.resolve_dependencies(
                    mir::MirTypeBridgeLocalInputV1 {
                        provider,
                        production: &core,
                        ordinary: &ordinary,
                    },
                    &mut identities,
                )?;
                Ok(Provider {
                    foundation,
                    identities,
                    ordinary,
                    bridge,
                    units,
                })
            };
            let resolved = resolve().map_err(|source| {
                semantic(crate::CrossConeLayoutMirReadError {
                    provider,
                    source: Box::new(source),
                })
            })?;
            let location = crate::MetadataLocation::Lir;
            let interface = with_compile_stage(&input.graph, profile, location, |metadata| {
                decode_stage_section(metadata, location, crate::lir_wasm_gc_capability())
            })
            .map_err(|error| sections(slot, error))?;
            positions[slot] = providers.len();
            providers.push(resolved);
            libraries.push(lir::wasm::Library {
                provider,
                target: target.id,
                interface,
            });
        }
        Ok(WasmDependencies {
            current: self.current,
            providers,
            libraries,
        })
    }
}
