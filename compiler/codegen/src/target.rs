//! Closed target/backend profiles accepted by Scoop codegen.
//!
//! Target choices stay in this projection; mechanical LIR lowering does not
//! discover a host platform or silently inherit LLVM defaults.

use std::fmt;

use inkwell::llvm_sys::core::LLVMGetVersion;
use inkwell::targets::{CodeModel, RelocMode, Target, TargetMachine, TargetTriple};
use inkwell::{AddressSpace, OptimizationLevel};
pub use scoop_lir::TargetProfileId;
use scoop_lir::{BackendProfile, LirTargetProfile, ValidatedLirTargetSelection};

use crate::CodegenError;

mod architecture;
mod deployment;
pub(crate) mod gc;
mod machine;
mod qualification;
mod tuning;
pub(crate) use tuning::TargetTuning;

const REQUIRED_LLVM_MAJOR: u32 = 22;
const REQUIRED_LLVM_MINOR: u32 = 1;

/// The LLVM library linked into this compiler process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LlvmVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl fmt::Display for LlvmVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

use scoop_lir::NativeObjectFormat as ObjectFormat;

/// Closed LLVM machine pipeline whose statepoint behavior was qualified for
/// this compiler.  The ordinary inkwell `Target::create_target_machine` API
/// selects LLVM 22.1's standard SelectionDAG pipeline; keeping that operation
/// behind this capability prevents callers from silently substituting another
/// instruction selector or a custom machine-pass pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MachinePipeline {
    Llvm22SelectionDagStandard,
}

impl MachinePipeline {
    fn create_target_machine(
        self,
        target: &Target,
        triple: &TargetTriple,
        profile: ValidatedBackendProfile,
        optimization: OptimizationLevel,
    ) -> Option<TargetMachine> {
        match self {
            Self::Llvm22SelectionDagStandard => target.create_target_machine(
                triple,
                profile.cpu,
                profile.features,
                optimization,
                profile.relocation,
                profile.code_model,
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FramePointerPolicy {
    All,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TailCallPolicy {
    Disabled,
}

/// LLVM address space used for moving managed references.
///
/// Keeping the value in a dedicated type makes it impossible for mechanical
/// lowering to substitute an unrelated integer or silently truncate a wider
/// profile field when constructing an inkwell pointer type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ManagedAddressSpace {
    number: u16,
    pub(crate) profile: LirTargetProfile,
}

impl ManagedAddressSpace {
    #[cfg(test)]
    pub(crate) const MOVING_GC: Self = Self::for_test(1);

    #[cfg(test)]
    pub(crate) const fn for_test(value: u16) -> Self {
        Self {
            number: value,
            profile: scoop_target_data::DARWIN_AARCH64,
        }
    }

    pub(crate) fn inkwell(self) -> AddressSpace {
        AddressSpace::from(self.number)
    }

    pub(crate) fn llvm(self) -> u32 {
        u32::from(self.number)
    }

    pub(crate) fn data_layout(
        self,
        target: &inkwell::targets::TargetData,
    ) -> inkwell::data_layout::DataLayout {
        if target
            .get_data_layout()
            .as_str()
            .to_string_lossy()
            .split('-')
            .filter_map(|field| field.strip_prefix("ni:"))
            .flat_map(|spaces| spaces.split(':'))
            .any(|s| s.parse::<u32>() == Ok(self.llvm()))
        {
            return target.get_data_layout();
        }
        let layout = format!(
            "{}-ni:{}",
            target.get_data_layout().as_str().to_string_lossy(),
            self.llvm(),
        );
        inkwell::targets::TargetData::create(&layout).get_data_layout()
    }
}

/// A complete, immutable LIR-to-LLVM backend projection.
///
/// Fields are private so callers cannot construct a contradictory partial
/// profile. New targets are admitted only by the shared toolchain registry and
/// this module's closed selection-to-backend refinement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ValidatedBackendProfile {
    lir_target_selection: ValidatedLirTargetSelection,
    canonical_triple: &'static str,
    llvm_triple: &'static str,
    tuning: TargetTuning,
    mutator_storage: scoop_target_data::MutatorStorage,
    deployment: deployment::ObjectDeployment,
    cpu: &'static str,
    features: &'static str,
    optimization: scoop_lir::OptimizationMode,
    debug_info: scoop_lir::DebugInfoLevel,
    debug_information_format: scoop_lir::BackendDebugInformationFormatV1,
    relocation: RelocMode,
    code_model: CodeModel,
    object_format: ObjectFormat,
    writable_storage_section: &'static str,
    zero_fill_storage_section: &'static str,
    c_string_section: &'static str,
    llvm_architecture: scoop_lir::LlvmArchitecture,
    red_zone: scoop_lir::BackendRedZoneV1,
    machine_pipeline: MachinePipeline,
    managed_address_space: ManagedAddressSpace,
    frame_pointers: FramePointerPolicy,
    tail_calls: TailCallPolicy,
}

impl ValidatedBackendProfile {
    const fn from_definition(
        definition: scoop_target_data::TargetDefinition,
        deployment: deployment::ObjectDeployment,
    ) -> Self {
        let selection = definition.selection;
        let object_format = selection.target().native_object_format();
        let (writable_storage_section, zero_fill_storage_section, c_string_section) =
            match object_format {
                ObjectFormat::MachO64 => (
                    "__DATA,__data",
                    "__DATA,__bss",
                    "__TEXT,__cstring,cstring_literals",
                ),
                ObjectFormat::Elf32 | ObjectFormat::Wasm | ObjectFormat::Elf64 => {
                    (".data", ".bss", ".rodata.str1.1")
                }
                ObjectFormat::Coff64 => (".data", ".bss", ".rdata$scoop.strings"),
            };
        Self {
            lir_target_selection: selection,
            canonical_triple: definition.canonical(),
            llvm_triple: definition.llvm_triple,
            tuning: TargetTuning::for_target(definition),
            mutator_storage: definition.mutator_storage(),
            deployment,
            cpu: selection.backend().contract().cpu,
            features: selection.backend().contract().features,
            optimization: scoop_lir::OptimizationMode::Debug,
            debug_info: scoop_lir::DebugInfoLevel::None,
            debug_information_format: selection.backend().contract().debug_information,
            relocation: if matches!(object_format, ObjectFormat::Wasm) {
                RelocMode::Static
            } else {
                RelocMode::PIC
            },
            code_model: CodeModel::Default,
            object_format,
            writable_storage_section,
            zero_fill_storage_section,
            c_string_section,
            llvm_architecture: selection.backend().contract().llvm_architecture,
            red_zone: selection.backend().contract().red_zone,
            machine_pipeline: MachinePipeline::Llvm22SelectionDagStandard,
            managed_address_space: ManagedAddressSpace {
                number: 1,
                profile: selection.target(),
            },
            frame_pointers: FramePointerPolicy::All,
            tail_calls: TailCallPolicy::Disabled,
        }
    }

    pub fn from_selection(
        selection: ValidatedLirTargetSelection,
        native: &scoop_lir::CBridgeToolchainContractV1,
    ) -> Result<Self, CodegenError> {
        let deployment_profile = scoop_target_data::definition(selection.target().id())
            .filter(|definition| definition.selection == selection)
            .ok_or_else(|| {
                CodegenError::internal(format!(
                    "unsupported target/backend contract for `{}`",
                    selection.target().contract().canonical_triple()
                ))
            })?
            .deployment;
        let deployment =
            deployment::ObjectDeployment::from_contract(selection, deployment_profile, native)?;
        Self::select(selection, deployment)
    }

    #[cfg(test)]
    pub(crate) fn for_selection(
        selection: ValidatedLirTargetSelection,
    ) -> Result<Self, CodegenError> {
        let definition = scoop_target_data::definition(selection.target().id())
            .filter(|definition| definition.selection == selection)
            .ok_or_else(|| {
                CodegenError::internal(format!(
                    "unsupported target/backend contract for `{}`",
                    selection.target().contract().canonical_triple()
                ))
            })?;
        let deployment = deployment::ObjectDeployment::for_test(definition.deployment);
        Self::select(selection, deployment)
    }

    fn select(
        selection: ValidatedLirTargetSelection,
        deployment: deployment::ObjectDeployment,
    ) -> Result<Self, CodegenError> {
        let definition = scoop_target_data::definition(selection.target().id())
            .filter(|definition| definition.selection == selection)
            .ok_or_else(|| {
                CodegenError::internal(format!(
                    "unsupported target/backend contract for `{}`",
                    selection.target().contract().canonical_triple()
                ))
            })?;
        validate_linked_llvm()?;
        Ok(Self::from_definition(definition, deployment))
    }

    pub fn with_optimization(mut self, mode: scoop_lir::OptimizationMode) -> Self {
        self.optimization = mode;
        self
    }

    pub const fn optimization(self) -> scoop_lir::OptimizationMode {
        self.optimization
    }

    pub fn with_debug_info(mut self, level: scoop_lir::DebugInfoLevel) -> Self {
        self.debug_info = level;
        self
    }

    pub const fn debug_info(self) -> scoop_lir::DebugInfoLevel {
        self.debug_info
    }

    pub(crate) const fn debug_information_format(
        self,
    ) -> scoop_lir::BackendDebugInformationFormatV1 {
        self.debug_information_format
    }

    pub fn id(self) -> TargetProfileId {
        self.lir_target_selection.target().id()
    }

    /// Complete LIR-facing target capabilities selected by this backend
    /// profile. The driver passes this exact value into LIR lowering; codegen
    /// later requires the finished module to carry the same value.
    pub const fn lir_target_profile(self) -> LirTargetProfile {
        self.lir_target_selection.target()
    }

    pub const fn backend_profile(self) -> BackendProfile {
        self.lir_target_selection.backend()
    }

    /// The exact closed LIR/backend selection represented by this backend
    /// projection.
    pub const fn lir_target_selection(self) -> ValidatedLirTargetSelection {
        self.lir_target_selection
    }

    pub fn canonical_triple(self) -> &'static str {
        self.canonical_triple
    }

    pub fn llvm_triple(self) -> &'static str {
        self.llvm_triple
    }

    pub(crate) const fn tuning(self) -> TargetTuning {
        self.tuning
    }

    pub fn managed_address_space(self) -> u32 {
        self.managed_address_space.llvm()
    }

    pub(crate) fn managed_address_space_contract(self) -> ManagedAddressSpace {
        self.managed_address_space
    }

    pub(crate) const fn writable_storage_section(self) -> &'static str {
        self.writable_storage_section
    }

    pub(crate) const fn zero_fill_storage_section(self) -> &'static str {
        self.zero_fill_storage_section
    }

    pub(crate) const fn read_only_metadata_section(self) -> &'static str {
        match self.object_format {
            ObjectFormat::MachO64 => "__DATA_CONST,__const",
            ObjectFormat::Elf32 | ObjectFormat::Wasm | ObjectFormat::Elf64 => {
                ".data.rel.ro.scoop.metadata"
            }
            ObjectFormat::Coff64 => ".rdata$scoop.metadata",
        }
    }

    pub(crate) const fn c_string_section(self) -> &'static str {
        self.c_string_section
    }

    /// Closed backend projection used by codegen tests that deliberately do
    /// not require C-bridge, runtime-build, or final-link capabilities.
    #[cfg(test)]
    pub(crate) const fn darwin_aarch64_for_test() -> Self {
        Self::from_definition(
            scoop_target_data::definition(scoop_target_data::DARWIN_AARCH64_ID)
                .expect("registered test target"),
            deployment::ObjectDeployment::DARWIN_TEST,
        )
    }

    pub(crate) fn disable_red_zone(self) -> bool {
        match self.red_zone {
            scoop_lir::BackendRedZoneV1::Enabled => false,
            scoop_lir::BackendRedZoneV1::Disabled => true,
        }
    }

    pub(crate) fn frame_pointer_attribute(self) -> &'static str {
        match self.frame_pointers {
            FramePointerPolicy::All => "all",
        }
    }

    pub(crate) fn disable_tail_calls_attribute(self) -> &'static str {
        match self.tail_calls {
            TailCallPolicy::Disabled => "true",
        }
    }

    #[cfg(test)]
    pub(crate) fn with_managed_address_space_for_test(mut self, value: u16) -> Self {
        self.managed_address_space = ManagedAddressSpace::for_test(value);
        self
    }

    pub(crate) fn create_target_machine(self) -> Result<TargetMachine, CodegenError> {
        self.create_target_machine_with_optimization(match self.optimization {
            scoop_lir::OptimizationMode::Debug => OptimizationLevel::None,
            scoop_lir::OptimizationMode::Release => OptimizationLevel::Default,
        })
    }

    pub(crate) fn validate_lir_target_profile(
        self,
        actual: LirTargetProfile,
    ) -> Result<(), CodegenError> {
        if actual == self.lir_target_selection.target() {
            return Ok(());
        }
        Err(CodegenError::internal(format!(
            "LIR target profile `{}` does not match codegen target profile `{}`",
            actual.id().canonical_name(),
            self.id().canonical_name(),
        ))
        .with_code(scoop_source::DiagnosticCode::ICE2201))
    }

    #[cfg(test)]
    pub(crate) fn create_qualification_target_machine(
        self,
        optimization: OptimizationLevel,
    ) -> Result<TargetMachine, CodegenError> {
        self.create_target_machine_with_optimization(optimization)
    }

    fn create_target_machine_with_optimization(
        self,
        optimization: OptimizationLevel,
    ) -> Result<TargetMachine, CodegenError> {
        machine::initialize_process_options();
        architecture::initialize(self.llvm_architecture)?;
        let triple = TargetTriple::create(
            &self
                .deployment
                .triple(self.llvm_triple(), self.lir_target_profile().architecture()),
        );
        let target = Target::from_triple(&triple).map_err(|error| {
            CodegenError::backend(
                format!("no target for {}: {error}", self.canonical_triple),
                error,
            )
        })?;
        let machine = self
            .machine_pipeline
            .create_target_machine(&target, &triple, self, optimization)
            .ok_or_else(|| {
                CodegenError::internal(format!(
                    "failed to create target machine for {}",
                    self.canonical_triple
                ))
            })?;
        qualification::validate_target_machine(self, &machine)?;
        Ok(machine)
    }
}

/// Read and validate the LLVM version linked into this compiler process.
pub fn linked_llvm_version() -> LlvmVersion {
    let mut major = 0;
    let mut minor = 0;
    let mut patch = 0;
    // SAFETY: all three pointers refer to live `u32` values for the duration
    // of the call, exactly as required by LLVM's C API.
    unsafe { LLVMGetVersion(&mut major, &mut minor, &mut patch) };
    LlvmVersion {
        major,
        minor,
        patch,
    }
}

fn validate_linked_llvm() -> Result<LlvmVersion, CodegenError> {
    validate_llvm_version(linked_llvm_version())
}

fn validate_llvm_version(version: LlvmVersion) -> Result<LlvmVersion, CodegenError> {
    if version.major == REQUIRED_LLVM_MAJOR && version.minor == REQUIRED_LLVM_MINOR {
        Ok(version)
    } else {
        Err(CodegenError::backend_message(format!(
            "unsupported LLVM backend {version}; Scoop requires LLVM \
             {REQUIRED_LLVM_MAJOR}.{REQUIRED_LLVM_MINOR}"
        ))
        .with_code(scoop_source::DiagnosticCode::E2303))
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) fn installed_targets()
-> impl Iterator<Item = &'static scoop_target_data::TargetDefinition> {
    use scoop_lir::LlvmArchitecture;
    scoop_target_data::TARGETS.iter().filter(|target| {
        match target.selection.backend().contract().llvm_architecture {
            LlvmArchitecture::Arm => cfg!(llvm_arm),
            LlvmArchitecture::WebAssembly => cfg!(llvm_webassembly),
            LlvmArchitecture::Aarch64 | LlvmArchitecture::X86 => true,
        }
    })
}
