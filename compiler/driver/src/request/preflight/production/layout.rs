//! Complete source, type, layout, and object products for the normal CLI path.

use super::*;
use scoop_hir as hir;
use scoop_lir as lir;
use scoop_mir as mir;
use scoop_slib as slib;

mod errors;
mod identities;
mod imports;
mod optimization_report;
mod symbol_report;
use LayoutProductionError as Error;
pub use errors::LayoutProductionError;

#[allow(clippy::too_many_arguments)]
pub(super) fn assemble(
    hir: current_hir::CurrentConeHirArtifacts,
    request: ValidatedSingleConeBuildRequest<'_>,
    cone: slib::ConeRecord,
    temporary_parent: &Path,
    machine_dependencies: protocols::Dependencies,
    dump: &mut Vec<EmittedStageDump>,
    stop_after: Option<StageDumpKind>,
    work: &mut native::Work,
) -> Result<ControlFlow<(), protocols::MachineProduct>, CurrentConeProductionFailure> {
    let imports = machine_dependencies.mir_imports();
    let selected = imports
        .project_dependency_callables_to_mir(&hir.hir)
        .map_err(CurrentConeMirStageError::DependencyProjection)
        .map_err(CurrentConeProductionFailure::Mir)?;
    let mut report = matches!(request.emit(), StageDumpPolicy::Stages(stages)
        if stages.contains(StageDumpKind::Optimizations))
    .then(mir::optimization_report::OptimizationReport::default);
    let profile = request
        .profile_use()
        .map(|path| {
            crate::profiling::read_profile(
                path,
                Some(request.target_selection().canonical_triple()),
            )
        })
        .transpose()
        .map_err(CurrentConeProductionFailure::ProfileUse)?;
    let profiling = match &profile {
        Some(profile) => scoop_mir_lower::ProfilingInput::Use(&profile.feedback),
        None if request.instrumentation() == scoop_profile::Instrumentation::Generate => {
            scoop_mir_lower::ProfilingInput::Generate
        }
        None if request.optimization() == lir::OptimizationMode::Release
            && matches!(request.emit(),
            StageDumpPolicy::Stages(stages) if stages.contains(StageDumpKind::Symbols)) =>
        {
            scoop_mir_lower::ProfilingInput::SampleMap
        }
        None => scoop_mir_lower::ProfilingInput::Off,
    };
    let mir = hir
        .machine_input()
        .lower_selected_mir(
            selected,
            match request.optimization() {
                lir::OptimizationMode::Debug => scoop_mir_lower::MirOptimizationOptions::default(),
                lir::OptimizationMode::Release => {
                    use scoop_mir_lower::{MirOptimizationOptions, ReceiverFeedback};
                    let receivers = match request.current() {
                        ValidatedCurrentConeInput::Manifest { manifest } => {
                            match manifest.parsed().semantic().receiver_profile() {
                                scoop_manifest::ReceiverProfile::Collect if profile.is_some() => {
                                    ReceiverFeedback::Indexed
                                }
                                scoop_manifest::ReceiverProfile::Collect => {
                                    ReceiverFeedback::Collect
                                }
                                scoop_manifest::ReceiverProfile::Use(rows) => {
                                    ReceiverFeedback::Use(rows)
                                }
                                scoop_manifest::ReceiverProfile::Off => ReceiverFeedback::Off,
                            }
                        }
                        ValidatedCurrentConeInput::SingleFile { .. } => ReceiverFeedback::Off,
                    };
                    let mut options = MirOptimizationOptions::release(request.optimizer());
                    if matches!(machine_dependencies, protocols::Dependencies::Wasm(..)) {
                        // Only Scoop's native collector requires explicit loop polls.
                        options.poll_chunking = false;
                    }
                    MirOptimizationOptions {
                        profile_optimizations: request.profile_optimizations(),
                        receivers,
                        ..options
                    }
                }
            },
            report.as_mut(),
            profiling,
        )
        .map_err(CurrentConeProductionFailure::Mir)?;
    let mut profile_use = mir.strong.module().meta.profiling.use_summary();
    if request.profile_use_required()
        && !profile_use
            .as_ref()
            .is_some_and(scoop_profile::UseSummary::used)
    {
        return Err(CurrentConeProductionFailure::ProfileUse(crate::profiling::ProfileInputError(
            "profile feedback was not consumed by any optimization; train the current program again".into())));
    }
    dump.extend(capture_stage_dump(
        request.emit(),
        StageDumpKind::Mir,
        || {
            scoop_mir::dump(
                mir.strong.module(),
                request.target_selection().source_target().platform,
            )
        },
    ));
    if stop_after == Some(StageDumpKind::Mir) {
        return Ok(ControlFlow::Break(()));
    }
    if let Some(report) = report {
        let foundations = std::iter::once(&hir.foundation)
            .chain(
                request
                    .dependencies()
                    .semantic()
                    .hir_metadata()
                    .map(|metadata| metadata.foundation),
            )
            .collect::<Vec<_>>();
        dump.push(EmittedStageDump::new(
            StageDumpKind::Optimizations,
            optimization_report::render(
                mir.strong.module(),
                mir.strong.selected_callables(),
                &foundations,
                (request.optimization() == lir::OptimizationMode::Release)
                    .then(|| request.optimizer()),
                &report,
            ),
        ));
    }
    if stop_after == Some(StageDumpKind::Optimizations) {
        return Ok(ControlFlow::Break(()));
    }
    let (identities, coordinates) = protocols::type_identities(
        &hir,
        &mir,
        &imports,
        request.dependencies().semantic(),
        cone.coordinate(),
    )
    .map_err(CurrentConeLirStageError::Identity)
    .map_err(CurrentConeProductionFailure::Lir)?;
    let foundation = hir.foundation;
    let source = scoop_hir_lower::produce_cross_cone_type_semantics(
        &hir.hir,
        hir::SharedTypeMetadataV1 {
            provider: cone.identity(),
            identities: &identities,
            foundation: &foundation,
            public: &hir.cross_cone_section,
        },
        &request
            .dependencies()
            .semantic()
            .hir_metadata()
            .collect::<Vec<_>>(),
    )
    .map_err(Error::HirTypes)?;
    let mir_input = scoop_mir_lower::MirTypeBridgeExportInputV1 {
        hir: &hir.hir,
        public: &hir.cross_cone_section,
        source: &source,
        mir: &mir.strong,
        ordinary: &mir.public,
        dependency_objects: mir.strong.selected_callables().objects(),
        identities: &identities,
    };
    let mir_exports = scoop_mir_lower::lower_type_bridge_exports(
        mir_input,
        scoop_mir_lower::MirTypeBridgeDependencyTablesV1 {
            types: &imports
                .providers()
                .map(|d| d.bridge.exports().types())
                .collect::<Vec<_>>(),
            callables: &imports
                .providers()
                .map(|d| d.bridge.exports().callables())
                .collect::<Vec<_>>(),
            direct_callables: &imports.providers().map(|d| d.ordinary).collect::<Vec<_>>(),
            dispatch: &imports
                .providers()
                .map(|d| d.bridge.exports().dispatch())
                .collect::<Vec<_>>(),
        },
    )
    .map_err(Error::MirExports)?;
    let mir_uses =
        scoop_mir_lower::lower_type_bridge_dependencies(mir_input).map_err(Error::MirUses)?;
    drop(hir.hir);
    drop(hir.nominal_classifier);
    let units = scoop_mir_lower::lower_type_bridge_initialization_units(&mir.strong)
        .map_err(Error::MirUses)?;
    let mir_section = mir::CrossConeMirTypeBridgeSectionV1::try_new(
        mir::MirTypeBridgeLocalInputV1 {
            provider: cone.identity(),
            production: mir.strong.production(),
            ordinary: &mir.public,
        },
        mir_exports,
        units,
        &imports
            .providers()
            .map(|d| d.bridge.dependency_view(d.units))
            .collect::<Vec<_>>(),
        &mir_uses,
        &identities,
    )
    .map_err(Error::MirSection)?;
    let native_dependencies = match machine_dependencies {
        protocols::Dependencies::Native(ref dependencies) => dependencies,
        protocols::Dependencies::Wasm(target, ref dependencies) => {
            let prepared =
                scoop_lir_lower::wasm::prepare(&mir.strong, target, dependencies.libraries())
                    .map_err(CurrentConeLirStageError::Lowering)
                    .map_err(CurrentConeProductionFailure::Lir)?;
            let plans = scoop_codegen_wasm::plan(prepared.abi_input()).map_err(Error::Wasm)?;
            let output = prepared
                .complete(plans)
                .map_err(scoop_lir_lower::LirLoweringError::from)
                .map_err(CurrentConeLirStageError::Lowering)
                .map_err(CurrentConeProductionFailure::Lir)?;
            dump.extend(capture_stage_dump(
                request.emit(),
                StageDumpKind::Lir,
                || lir::wasm::dump(output.module()),
            ));
            if stop_after == Some(StageDumpKind::Lir) {
                return Ok(ControlFlow::Break(()));
            }
            let members = scoop_codegen_wasm::emit(&output).map_err(Error::Wasm)?;
            dump.extend(capture_stage_dump(
                request.emit(),
                StageDumpKind::Symbols,
                || {
                    let foundations = std::iter::once(&foundation)
                        .chain(
                            request
                                .dependencies()
                                .semantic()
                                .hir_metadata()
                                .map(|metadata| metadata.foundation),
                        )
                        .collect::<Vec<_>>();
                    symbol_report::wasm(
                        &mir.strong.module().meta.profiling.sample_functions,
                        mir.strong.foundation(),
                        &members,
                        &identities,
                        &foundations,
                        dependencies,
                    )
                },
            ));
            if stop_after == Some(StageDumpKind::Symbols) {
                return Ok(ControlFlow::Break(()));
            }
            let producer = slib::ProducerRecord::new(concat!("scoopc/", env!("CARGO_PKG_VERSION")))
                .map_err(CurrentConeProductionFailure::Producer)?;
            work.release_frontend();
            let objects = native::compile(request.request, cone.identity(), work)
                .map_err(CurrentConeProductionFailure::Native)?;
            let artifact = slib::write_wasm_artifact(slib::WasmArtifactInput {
                objects,
                libraries: native::libraries(request.request)
                    .map_err(CurrentConeProductionFailure::Native)?,
                cxx: native::cxx(request.request),
                producer,
                cone,
                dependencies: request.dependencies().direct_dependencies().to_vec(),
                members: &members,
                tests: hir.test_directory.as_ref(),
                source: slib::SourceMetadataInput {
                    hir_foundation: &foundation,
                    hir_production: &hir.production_section,
                    hir_cross_cone: hir.cross_cone_section,
                    hir_type_semantics: &source,
                    mir_foundation: mir.strong.foundation(),
                    mir_production: mir.strong.production(),
                    mir_cross_cone: &mir.public,
                    mir_type_bridge: &mir_section,
                },
            })
            .map_err(Error::WasmArtifact)?;
            return Ok(ControlFlow::Continue(protocols::MachineProduct {
                artifact,
                profile_map: None,
                profile_use: None,
                compiler_inputs: vec![],
            }));
        }
    };
    let closure = native_dependencies.semantic();
    let dependencies = closure.layout_dependencies().collect::<Vec<_>>();
    let selected = closure
        .project_dependency_callables_to_lir(mir.strong.selected_callables())
        .map_err(CurrentConeLirStageError::DependencyProjection)
        .map_err(CurrentConeProductionFailure::Lir)?;
    let selected_layout = select_lir_dependencies(
        &mir.strong,
        mir_section
            .initialization_uses()
            .records()
            .iter()
            .map(|usage| (usage.provider(), usage.dependency_unit())),
        &dependencies,
        request.target().lir_target(),
    )?;
    let initialization = imports::initialization(&mir_section, &dependencies, &selected_layout)?;
    let diagnostics =
        scoop_identity::ExactTypeDiagnosticCatalog::try_new(&identities, &coordinates)
            .map_err(CurrentConeLirStageError::DiagnosticCatalog)
            .map_err(CurrentConeProductionFailure::Lir)?;
    let (lir, lir_public) = machine::lower_selected_lir(
        request.optimization(),
        &mir.strong,
        &mir.public,
        &selected,
        request.target().lir_target(),
        &selected_layout,
        &diagnostics,
    )
    .map_err(CurrentConeProductionFailure::Lir)?;
    drop(selected);
    drop(diagnostics);
    let mut pending = scoop_identity::PendingIdentityValidation::from_graph(identities);
    if let (Some(profile), Some(summary)) = (&profile, &mut profile_use)
        && lir
            .module()
            .target
            .meta
            .target_profile
            .native_object_format()
            == lir::NativeObjectFormat::MachO64
    {
        summary.hot_calls = lir.module().hot_calls(&profile.feedback);
    }
    lir.foundation()
        .as_canonical()
        .register_identities(&mut pending)
        .map_err(CurrentConeLirStageError::Identity)
        .map_err(CurrentConeProductionFailure::Lir)?;
    let identities = pending
        .finish()
        .map_err(CurrentConeLirStageError::Identity)
        .map_err(CurrentConeProductionFailure::Lir)?;
    let direct = request
        .dependencies()
        .direct_dependencies()
        .iter()
        .map(slib::DependencyRecord::identity)
        .collect::<Vec<_>>();
    let registration = lir
        .build_production_section_v2(
            cone.coordinate().clone(),
            &direct,
            scoop_lir_lower::lower_entry_production_source(mir.strong.production().entry_bridge()),
            &initialization,
        )
        .map_err(|error| Error::Registration(Box::new(error)))?;
    dump.extend(capture_stage_dump(
        request.emit(),
        StageDumpKind::Lir,
        || {
            let mut text = scoop_lir::dump(lir.module());
            text.push_str(&scoop_lir::dump_initialization_dependencies(
                registration.initialization_registrations(),
            ));
            text
        },
    ));
    if stop_after == Some(StageDumpKind::Lir) {
        return Ok(ControlFlow::Break(()));
    }
    dump.extend(capture_stage_dump(
        request.emit(),
        StageDumpKind::Symbols,
        || {
            symbol_report::render(
                &mir.strong.module().meta.profiling.sample_functions,
                mir.strong.foundation(),
                lir.foundation(),
                &foundation,
                &identities,
                &dependencies,
            )
        },
    ));
    if stop_after == Some(StageDumpKind::Symbols) {
        return Ok(ControlFlow::Break(()));
    }
    let input = scoop_lir_lower::LayoutAbiExportInputV1 {
        mir: &mir.strong,
        lir: &lir,
        bridge: mir_section.exports(),
        ordinary: &lir_public,
        registration: &registration,
        identities: &identities,
        coordinates: &coordinates,
    };
    let dependency_layouts = dependencies
        .iter()
        .map(|d| d.lir_exports().layouts())
        .collect::<Vec<_>>();
    let dependency_callables = dependencies
        .iter()
        .map(|d| d.lir_exports().callables())
        .collect::<Vec<_>>();
    let export_dependencies = scoop_lir_lower::LayoutAbiExportDependenciesV1 {
        layouts: &dependency_layouts,
        callables: &dependency_callables,
        direct_callables: &dependencies
            .iter()
            .map(|d| d.lir_exports().direct_callables())
            .collect::<Vec<_>>(),
    };
    let exports = scoop_lir_lower::lower_layout_abi_exports(input, export_dependencies)
        .map_err(Error::LayoutExports)?;
    let roots = scoop_lir_lower::lower_layout_abi_dependencies(
        input,
        export_dependencies,
        &exports,
        &mir_uses,
    )
    .map_err(Error::LayoutUses)?;
    let section = selected_layout
        .into_layout_section(exports, &roots)
        .map_err(Error::Selection)?;
    drop(identities);
    let (mir_foundation, mir_production) = mir.strong.into_metadata();
    let profile_map =
        (request.instrumentation() == scoop_profile::Instrumentation::Generate).then(|| {
            scoop_codegen::profiling::profile_map(
                lir.module(),
                request.target().lir_target().contract().canonical_triple(),
            )
        });
    let producer = slib::ProducerRecord::new(concat!("scoopc/", env!("CARGO_PKG_VERSION")))
        .map_err(CurrentConeProductionFailure::Producer)?;
    let mut fields = std::collections::HashMap::new();
    if !hir.c_exports.is_empty() {
        fields.extend(foundation.declared_field_names());
        for provider in request.dependencies().semantic().hir_metadata() {
            fields.extend(provider.foundation.declared_field_names());
        }
    }
    let (header, export_source) = scoop_codegen::render_c_exports(
        &lir,
        &fields,
        hir.c_exports
            .iter()
            .map(|e| (e.symbol.as_str(), e.convention.as_str())),
    )
    .map_err(Error::Codegen)?;
    let cone = if header.is_empty() {
        cone
    } else {
        cone.with_native_header(header)
    };
    let identity = cone.identity();
    let ordinary = crate::CrossConeArtifactMetadataInputV1::new(
        producer,
        cone,
        request.dependencies().direct_dependencies().to_vec(),
        &foundation,
        &hir.production_section,
        hir.cross_cone_section,
        &mir_foundation,
        &mir_production,
        &mir.public,
        &lir_public,
    );
    let metadata = crate::CrossConeLayoutArtifactMetadataInputV1::new(
        ordinary,
        &source,
        &mir_section,
        &section,
    )
    .map_err(Error::Artifact)?
    .with_test_directory(hir.test_directory)
    .with_instrumentation(request.instrumentation());
    drop(mir_section);
    drop(section);
    drop(source);
    drop(foundation);
    drop(hir.production_section);
    drop(mir_foundation);
    drop(mir_production);
    drop(mir.public);
    drop(lir_public);
    let protocols::Dependencies::Native(machine_dependencies) = machine_dependencies else {
        unreachable!("Wasm publication is complete")
    };
    let publication_dependencies = machine_dependencies.into_publication_dependencies();
    let loaded = request.request;
    drop(request);
    let target = loaded.target.production();
    let backend = scoop_codegen::ValidatedBackendProfile::from_selection(
        target.lir_target_selection(),
        target.c_bridge_toolchain().profile().contract(),
    )
    .map_err(Error::Codegen)?
    .with_optimization(loaded.optimization)
    .with_debug_info(loaded.debug_info);
    work.release_frontend();
    let objects = scoop_codegen::emit_object_set_v2(&lir, registration, backend, work.workers())
        .map_err(Error::Codegen)?;
    let generated_slot = work.workers().acquire();
    let generated = crate::generated_c::emit_c_bridge_object_set(
        &lir,
        temporary_parent,
        &target
            .c_bridge_toolchain()
            .clone()
            .with_optimization(loaded.optimization),
    )
    .map_err(Error::Codegen)?;
    drop(generated_slot);
    drop(lir);
    let mut native_objects = super::native::compile(loaded, identity, work)
        .map_err(CurrentConeProductionFailure::Native)?;
    if !export_source.is_empty() {
        native_objects.push(
            super::native::compile_exports(
                identity,
                temporary_parent,
                &target
                    .c_bridge_toolchain()
                    .clone()
                    .with_optimization(loaded.optimization),
                &export_source,
            )
            .map_err(CurrentConeProductionFailure::Native)?,
        );
    }
    metadata
        .with_dependencies(&publication_dependencies)
        .with_native_objects(native_objects)
        .with_native_libraries(
            super::native::libraries(loaded).map_err(CurrentConeProductionFailure::Native)?,
        )
        .with_native_cxx(super::native::cxx(loaded))
        .assemble(objects, generated, publication_dependencies.symbol_owners())
        .map(|artifact| {
            ControlFlow::Continue(protocols::MachineProduct {
                artifact,
                profile_map,
                profile_use,
                compiler_inputs: profile.map_or_else(Vec::new, |profile| profile.compiler_inputs),
            })
        })
        .map_err(Error::Artifact)
        .map_err(Into::into)
}
