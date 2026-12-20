//! Measured target choices for existing optimizations, independent of LLVM names.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TargetTuning {
    pub fold_exhaustive_switches: bool,
    pub interleave_float_transforms: bool,
    pub reuse_interface_values: bool,
    pub direct_array_regions: bool,
    pub allocation_initialization_limit: u64,
    pub optimize_tlab_range: bool,
    pub reuse_thread_addresses: bool,
    pub retain_card_stack_reloads: bool,
    pub explicit_call_root_slots: bool,
}

impl TargetTuning {
    pub(super) const fn for_target(target: scoop_target_data::TargetDefinition) -> Self {
        match target.tuning {
            scoop_target_data::CodegenTuning::DarwinAarch64 => Self {
                fold_exhaustive_switches: false,
                interleave_float_transforms: matches!(
                    target.os,
                    scoop_target_data::TargetOs::Darwin
                ),
                // Snapshot forwarding regressed reference-copy kernels.
                reuse_interface_values: false,
                direct_array_regions: true,
                allocation_initialization_limit: 128,
                optimize_tlab_range: true,
                reuse_thread_addresses: true,
                retain_card_stack_reloads: true,
                explicit_call_root_slots: true,
            },
            scoop_target_data::CodegenTuning::Generic
            | scoop_target_data::CodegenTuning::LinuxAarch64 => Self {
                fold_exhaustive_switches: false,
                interleave_float_transforms: false,
                reuse_interface_values: false,
                direct_array_regions: false,
                allocation_initialization_limit: 64,
                optimize_tlab_range: false,
                reuse_thread_addresses: false,
                retain_card_stack_reloads: true,
                explicit_call_root_slots: true,
            },
            scoop_target_data::CodegenTuning::X86_64 => Self {
                fold_exhaustive_switches: matches!(
                    target.native_environment,
                    scoop_target_data::NativeEnvironment::LinuxGnu
                ),
                interleave_float_transforms: false,
                reuse_interface_values: true,
                // Direct queries, larger initialization regions, range folding
                // and the extra TLS-cache register regressed measured kernels.
                direct_array_regions: false,
                allocation_initialization_limit: 64,
                optimize_tlab_range: false,
                reuse_thread_addresses: false,
                retain_card_stack_reloads: false,
                // A dedicated root slot regressed ordinary indirect calls on Intel.
                explicit_call_root_slots: false,
            },
        }
    }
}
