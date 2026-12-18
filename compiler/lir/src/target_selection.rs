/// All target-specific decisions used by the build and artifact boundaries.
/// A native selection includes an LLVM machine contract. A Wasm selection
/// carries the engine feature and linear address contract instead.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum CompilationTarget {
    Native(ValidatedLirTargetSelection),
    WasmGc(crate::wasm::GcTarget),
}

impl CompilationTarget {
    pub const fn source_target(self) -> scoop_identity::SourceTarget {
        use scoop_identity::{SourcePlatform, SourceTarget};
        let (platform, layout) = match self {
            Self::Native(native) => (SourcePlatform::Native, native.target().data_layout()),
            Self::WasmGc(gc) => (SourcePlatform::WasmGc, gc.layout),
        };
        SourceTarget {
            platform,
            maximum_address: layout.maximum_byte_extent(),
        }
    }

    pub fn fingerprints(
        self,
    ) -> Result<
        (
            crate::TargetProfileFingerprint,
            crate::BackendProfileFingerprint,
        ),
        scoop_wire::HashError,
    > {
        Ok(match self {
            Self::Native(t) => (t.target().fingerprint()?, t.backend().fingerprint()?),
            Self::WasmGc(t) => (
                crate::TargetProfileFingerprint::from_wasm(t)?,
                crate::BackendProfileFingerprint::from_wasm()?,
            ),
        })
    }

    pub const fn native(self) -> Option<ValidatedLirTargetSelection> {
        if let Self::Native(target) = self {
            Some(target)
        } else {
            None
        }
    }
    pub const fn id(self) -> scoop_identity::TargetProfileId {
        match self {
            Self::Native(t) => t.target().id(),
            Self::WasmGc(t) => t.id,
        }
    }
    pub const fn canonical_triple(self) -> &'static str {
        match self {
            Self::Native(t) => t.target().contract().canonical_triple(),
            Self::WasmGc(t) => t.canonical,
        }
    }
}

impl From<ValidatedLirTargetSelection> for CompilationTarget {
    fn from(selection: ValidatedLirTargetSelection) -> Self {
        Self::Native(selection)
    }
}

impl From<crate::wasm::GcTarget> for CompilationTarget {
    fn from(target: crate::wasm::GcTarget) -> Self {
        Self::WasmGc(target)
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ValidatedLirTargetSelection {
    target: crate::LirTargetProfile,
    backend: crate::BackendProfile,
}

impl ValidatedLirTargetSelection {
    pub const fn new(target: crate::LirTargetProfile, backend: crate::BackendProfile) -> Self {
        let object_target_matches = matches!(
            (
                target.object_target(),
                backend.contract().artifact_inspection
            ),
            (
                crate::ObjectTargetProfileV1::MachOAarch64,
                crate::ObjectTargetProfileV1::MachOAarch64
            ) | (
                crate::ObjectTargetProfileV1::MachOX86_64,
                crate::ObjectTargetProfileV1::MachOX86_64
            ) | (
                crate::ObjectTargetProfileV1::ElfAarch64,
                crate::ObjectTargetProfileV1::ElfAarch64
            ) | (
                crate::ObjectTargetProfileV1::ElfX86_64,
                crate::ObjectTargetProfileV1::ElfX86_64
            ) | (
                crate::ObjectTargetProfileV1::CoffAmd64,
                crate::ObjectTargetProfileV1::CoffAmd64
            )
        );
        if !object_target_matches {
            panic!("target and backend object profiles differ");
        }
        let architecture_matches = matches!(
            (target.architecture(), backend.contract().llvm_architecture),
            (
                crate::TargetArchitecture::Aarch64,
                crate::LlvmArchitecture::Aarch64
            ) | (
                crate::TargetArchitecture::X86_64,
                crate::LlvmArchitecture::X86
            )
        );
        if !architecture_matches {
            panic!("target and backend architectures differ");
        }
        let object_machine_matches = matches!(
            (target.architecture(), target.object_target().machine()),
            (
                crate::TargetArchitecture::Aarch64,
                crate::ObjectMachineV1::Aarch64
            ) | (
                crate::TargetArchitecture::X86_64,
                crate::ObjectMachineV1::X86_64
            )
        );
        if !object_machine_matches {
            panic!("target architecture and object machine differ");
        }
        let exception_model = target.exception_model();
        let unwind_image = target.object_target().unwind_image();
        if !unwind_image.supports_exception_model(exception_model) {
            panic!("target exception model and object unwind image differ");
        }
        let backend_contract = backend.contract();
        if !backend_contract
            .unwind_provider
            .supports_exception_model(exception_model)
        {
            panic!("target exception model and backend unwind provider differ");
        }
        let frame_machine_matches = matches!(
            (
                backend_contract.machine_frame_recovery.object_machine(),
                target.object_target().machine()
            ),
            (
                crate::ObjectMachineV1::Aarch64,
                crate::ObjectMachineV1::Aarch64
            ) | (
                crate::ObjectMachineV1::X86_64,
                crate::ObjectMachineV1::X86_64
            )
        );
        if !frame_machine_matches {
            panic!("backend frame recovery and object machine differ");
        }
        Self { target, backend }
    }

    pub const fn target(self) -> crate::LirTargetProfile {
        self.target
    }

    pub const fn backend(self) -> crate::BackendProfile {
        self.backend
    }
}
