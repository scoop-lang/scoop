use super::*;

impl ValidatedCompilerProtocols {
    pub(super) fn hir_input(&self) -> scoop_hir_lower::CoreProtocolInput {
        match self {
            Self::CurrentDeclarations => scoop_hir_lower::CoreProtocolInput::CurrentDeclarations,
            Self::Imported(inputs) => inputs.as_ref().clone().into(),
        }
    }
}

pub(super) struct MachineProduct {
    pub artifact: scoop_slib::AssembledCrossConeLayoutArtifactV1,
    pub profile_map: Option<scoop_profile::ProfileMap>,
    pub profile_use: Option<scoop_profile::UseSummary>,
    pub compiler_inputs: Vec<scoop_protocol::CompilerInputV1>,
}

pub(super) enum Dependencies {
    Native(Box<scoop_slib::ValidatedCrossConeArtifactClosure>),
    Wasm(scoop_lir::wasm::GcTarget, scoop_slib::WasmDependencies),
}
impl Dependencies {
    pub(super) fn mir_imports(&self) -> scoop_slib::MirImports<'_> {
        match self {
            Self::Native(closure) => closure.semantic().mir_imports(),
            Self::Wasm(_, closure) => closure.mir_imports(),
        }
    }
}

pub(super) fn lower_machine(
    hir: current_hir::CurrentConeHirArtifacts,
    request: ValidatedSingleConeBuildRequest<'_>,
    cone: scoop_slib::ConeRecord,
    temporary_parent: &Path,
    dump: &mut Vec<EmittedStageDump>,
    stop_after: Option<StageDumpKind>,
    work: &mut native::Work,
) -> Result<ControlFlow<(), MachineProduct>, CurrentConeProductionFailure> {
    let roots = hir.machine_dependency_providers();
    let dependencies = match request.target_selection() {
        scoop_lir::CompilationTarget::Native(_) => request
            .dependencies()
            .read_machine_dependencies(roots)
            .map(|d| Dependencies::Native(Box::new(d))),
        scoop_lir::CompilationTarget::WasmGc(target) => request
            .dependencies()
            .read_wasm_dependencies(roots)
            .map(|d| Dependencies::Wasm(target, d)),
    }
    .map_err(CurrentConeProductionFailure::Dependencies)?;
    layout::assemble(
        hir,
        request,
        cone,
        temporary_parent,
        dependencies,
        dump,
        stop_after,
        work,
    )
}

pub(super) fn type_identities(
    hir: &current_hir::CurrentConeHirArtifacts,
    mir: &machine::CurrentConeMirArtifacts,
    dependencies: &scoop_slib::MirImports<'_>,
    declarations: &scoop_slib::CompileDependencyClosure<'_>,
    coordinate: &ConeCoordinate,
) -> Result<
    (scoop_identity::ValidatedIdentityGraph, Vec<ConeCoordinate>),
    scoop_identity::IdentityValidationError,
> {
    let mut pending = scoop_identity::PendingIdentityValidation::new();
    pending.register_authority(hir.hir.output().export.cone)?;
    hir.foundation.register_identities(&mut pending)?;
    mir.strong.foundation().register_identities(&mut pending)?;
    let mut coordinates = vec![coordinate.clone()];
    for (coordinate, _) in declarations.identity_inputs() {
        coordinates.push(coordinate.clone());
    }
    let machine_providers = dependencies
        .providers()
        .map(|p| p.bridge.provider())
        .collect::<std::collections::BTreeSet<_>>();
    for input in declarations.hir_metadata() {
        if !machine_providers.contains(&input.provider) {
            pending.register_external_graph_authorities(input.identities)?;
        }
    }
    for provider in dependencies.providers() {
        pending.register_external_graph_authorities(provider.identities)?;
    }
    Ok((pending.finish()?, coordinates))
}
