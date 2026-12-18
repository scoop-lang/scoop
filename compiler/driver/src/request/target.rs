use scoop_lir::ValidatedLirTargetSelection;
use scoop_toolchain::ResolvedTargetProfile;

#[derive(Clone, Debug)]
pub(super) enum SelectedTarget {
    Frontend(ValidatedLirTargetSelection),
    WasmGc(
        scoop_lir::wasm::GcTarget,
        Box<scoop_toolchain::CToolchainOptions>,
    ),
    Production(Box<ResolvedTargetProfile>),
}

impl SelectedTarget {
    pub(super) fn selection(&self) -> scoop_lir::CompilationTarget {
        match self {
            Self::Frontend(target) => (*target).into(),
            Self::WasmGc(target, _) => (*target).into(),
            Self::Production(target) => target.lir_target_selection().into(),
        }
    }

    pub(super) fn production(&self) -> &ResolvedTargetProfile {
        match self {
            Self::Production(target) => target,
            Self::WasmGc(..) | Self::Frontend(_) => {
                unreachable!("only native production has a machine toolchain")
            }
        }
    }
}
