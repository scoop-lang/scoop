use scoop_lir::ValidatedLirTargetSelection;
use scoop_toolchain::ResolvedTargetProfile;

#[derive(Debug)]
pub(super) enum SelectedTarget {
    Frontend(ValidatedLirTargetSelection),
    WasmGc(scoop_lir::wasm::GcTarget),
    Production(Box<ResolvedTargetProfile>),
}

impl SelectedTarget {
    pub(super) fn selection(&self) -> scoop_lir::CompilationTarget {
        match self {
            Self::Frontend(target) => (*target).into(),
            Self::WasmGc(target) => (*target).into(),
            Self::Production(target) => target.lir_target_selection().into(),
        }
    }

    pub(super) fn production(&self) -> &ResolvedTargetProfile {
        match self {
            Self::Production(target) => target,
            Self::WasmGc(_) | Self::Frontend(_) => {
                unreachable!("only native production has a machine toolchain")
            }
        }
    }
}
