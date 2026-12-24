use std::fmt;

use scoop_wire::{Encoder, HashError, WireEncode, domain_separated_cbor_hash};

use super::{C_BRIDGE_CANONICAL_FLAGS_DOMAIN, write_hex};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum CanonicalCBridgeFlagContractV1 {
    DarwinAppleClangAarch64,
    DarwinAppleClangX86_64,
    LinuxGccX86_64,
    LinuxGccAarch64,
    LinuxClangAarch64,
    LinuxClangX86_64,
    WindowsClangAmd64,
    MobileElfClangAarch64,
    LinuxArmv7,
    WasiClang,
}

impl CanonicalCBridgeFlagContractV1 {
    pub const fn flags(self) -> &'static [CanonicalCBridgeFlagV1] {
        match self {
            Self::DarwinAppleClangAarch64 => &CanonicalCBridgeFlagV1::DARWIN_AARCH64,
            Self::DarwinAppleClangX86_64 => &CanonicalCBridgeFlagV1::DARWIN_X86_64,
            Self::LinuxGccX86_64 => &CanonicalCBridgeFlagV1::LINUX_GCC_X86_64,
            Self::LinuxGccAarch64 => &CanonicalCBridgeFlagV1::LINUX_GCC_AARCH64,
            Self::LinuxClangX86_64 => &CanonicalCBridgeFlagV1::LINUX_CLANG_X86_64,
            Self::LinuxClangAarch64 => &CanonicalCBridgeFlagV1::LINUX_CLANG_AARCH64,
            Self::LinuxArmv7 | Self::WasiClang => &[
                CanonicalCBridgeFlagV1::ExplicitCanonicalTarget,
                CanonicalCBridgeFlagV1::ExplicitResolvedSdkRoot,
                CanonicalCBridgeFlagV1::C11,
                CanonicalCBridgeFlagV1::RelocatableObject,
                CanonicalCBridgeFlagV1::SelectedOptimization,
                CanonicalCBridgeFlagV1::NoDebugInformation,
                CanonicalCBridgeFlagV1::NoCommonSymbols,
                CanonicalCBridgeFlagV1::OmitCompilerIdentification,
                CanonicalCBridgeFlagV1::NoStackProtector,
                CanonicalCBridgeFlagV1::NoBuiltinSubstitution,
                CanonicalCBridgeFlagV1::SeparateFunctionAndDataSections,
            ],
            Self::MobileElfClangAarch64 => &CanonicalCBridgeFlagV1::MOBILE_ELF_CLANG_AARCH64,
            Self::WindowsClangAmd64 => &CanonicalCBridgeFlagV1::WINDOWS_CLANG_AMD64,
        }
    }

    pub fn fingerprint(self) -> Result<CanonicalCBridgeFlagFingerprint, HashError> {
        domain_separated_cbor_hash(C_BRIDGE_CANONICAL_FLAGS_DOMAIN, &self)
            .map(|digest| CanonicalCBridgeFlagFingerprint(*digest.as_array()))
    }
}

impl WireEncode for CanonicalCBridgeFlagContractV1 {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        encoder.array(self.flags().len() as u64)?;
        for flag in self.flags() {
            flag.encode(encoder)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum CanonicalCBridgeFlagV1 {
    ExplicitCanonicalTarget,
    ExplicitResolvedSdkRoot,
    ExplicitMinimumDeployment,
    C11,
    RelocatableObject,
    SelectedOptimization,
    NoDebugInformation,
    NoCommonSymbols,
    OmitCompilerIdentification,
    NoStackProtector,
    PreserveAllFramePointers,
    UnwindTables,
    AsynchronousUnwindTables,
    NoBuiltinSubstitution,
    PositionIndependent,
    X86_64Baseline,
    Armv8ABaseline,
    WindowsSeh,
    WindowsCrt,
    Windows10Baseline,
    ReproducibleCoff,
    SeparateFunctionAndDataSections,
    NativeElfTls,
}

impl CanonicalCBridgeFlagV1 {
    pub const DARWIN_X86_64: [Self; 15] = [
        Self::ExplicitCanonicalTarget,
        Self::ExplicitResolvedSdkRoot,
        Self::ExplicitMinimumDeployment,
        Self::C11,
        Self::RelocatableObject,
        Self::SelectedOptimization,
        Self::NoDebugInformation,
        Self::NoCommonSymbols,
        Self::OmitCompilerIdentification,
        Self::NoStackProtector,
        Self::PreserveAllFramePointers,
        Self::UnwindTables,
        Self::AsynchronousUnwindTables,
        Self::NoBuiltinSubstitution,
        Self::X86_64Baseline,
    ];
    pub const WINDOWS_CLANG_AMD64: [Self; 19] = [
        Self::SeparateFunctionAndDataSections,
        Self::ExplicitCanonicalTarget,
        Self::ExplicitResolvedSdkRoot,
        Self::X86_64Baseline,
        Self::C11,
        Self::RelocatableObject,
        Self::SelectedOptimization,
        Self::NoDebugInformation,
        Self::NoCommonSymbols,
        Self::OmitCompilerIdentification,
        Self::NoStackProtector,
        Self::NoBuiltinSubstitution,
        Self::WindowsSeh,
        Self::PreserveAllFramePointers,
        Self::UnwindTables,
        Self::AsynchronousUnwindTables,
        Self::WindowsCrt,
        Self::Windows10Baseline,
        Self::ReproducibleCoff,
    ];
    pub const MOBILE_ELF_CLANG_AARCH64: [Self; 16] = [
        Self::SeparateFunctionAndDataSections,
        Self::ExplicitCanonicalTarget,
        Self::ExplicitResolvedSdkRoot,
        Self::Armv8ABaseline,
        Self::C11,
        Self::RelocatableObject,
        Self::SelectedOptimization,
        Self::NoDebugInformation,
        Self::NoCommonSymbols,
        Self::OmitCompilerIdentification,
        Self::NoStackProtector,
        Self::UnwindTables,
        Self::AsynchronousUnwindTables,
        Self::NoBuiltinSubstitution,
        Self::PositionIndependent,
        Self::NativeElfTls,
    ];
    pub const LINUX_CLANG_X86_64: [Self; 14] = Self::linux_clang(Self::X86_64Baseline);
    pub const LINUX_CLANG_AARCH64: [Self; 14] = Self::linux_clang(Self::Armv8ABaseline);

    const fn linux_clang(baseline: Self) -> [Self; 14] {
        [
            Self::SeparateFunctionAndDataSections,
            Self::ExplicitCanonicalTarget,
            baseline,
            Self::C11,
            Self::RelocatableObject,
            Self::SelectedOptimization,
            Self::NoDebugInformation,
            Self::NoCommonSymbols,
            Self::OmitCompilerIdentification,
            Self::NoStackProtector,
            Self::UnwindTables,
            Self::AsynchronousUnwindTables,
            Self::NoBuiltinSubstitution,
            Self::PositionIndependent,
        ]
    }
    pub const LINUX_GCC_X86_64: [Self; 13] = Self::linux_gcc(Self::X86_64Baseline);
    pub const LINUX_GCC_AARCH64: [Self; 13] = Self::linux_gcc(Self::Armv8ABaseline);

    const fn linux_gcc(baseline: Self) -> [Self; 13] {
        [
            Self::SeparateFunctionAndDataSections,
            baseline,
            Self::C11,
            Self::RelocatableObject,
            Self::SelectedOptimization,
            Self::NoDebugInformation,
            Self::NoCommonSymbols,
            Self::OmitCompilerIdentification,
            Self::NoStackProtector,
            Self::UnwindTables,
            Self::AsynchronousUnwindTables,
            Self::NoBuiltinSubstitution,
            Self::PositionIndependent,
        ]
    }
    pub const DARWIN_AARCH64: [Self; 14] = [
        Self::ExplicitCanonicalTarget,
        Self::ExplicitResolvedSdkRoot,
        Self::ExplicitMinimumDeployment,
        Self::C11,
        Self::RelocatableObject,
        Self::SelectedOptimization,
        Self::NoDebugInformation,
        Self::NoCommonSymbols,
        Self::OmitCompilerIdentification,
        Self::NoStackProtector,
        Self::PreserveAllFramePointers,
        Self::UnwindTables,
        Self::AsynchronousUnwindTables,
        Self::NoBuiltinSubstitution,
    ];

    const fn tag(self) -> u32 {
        match self {
            Self::ExplicitCanonicalTarget => 1,
            Self::ExplicitResolvedSdkRoot => 2,
            Self::ExplicitMinimumDeployment => 3,
            Self::C11 => 4,
            Self::RelocatableObject => 5,
            Self::SelectedOptimization => 15,
            Self::NoDebugInformation => 7,
            Self::NoCommonSymbols => 8,
            Self::OmitCompilerIdentification => 9,
            Self::NoStackProtector => 10,
            Self::PreserveAllFramePointers => 19,
            Self::UnwindTables => 17,
            Self::AsynchronousUnwindTables => 18,
            Self::NoBuiltinSubstitution => 13,
            Self::PositionIndependent => 14,
            Self::X86_64Baseline => 16,
            Self::Armv8ABaseline => 25,
            Self::WindowsSeh => 20,
            Self::WindowsCrt => 21,
            Self::Windows10Baseline => 22,
            Self::ReproducibleCoff => 23,
            Self::SeparateFunctionAndDataSections => 24,
            Self::NativeElfTls => 26,
        }
    }
}

impl WireEncode for CanonicalCBridgeFlagV1 {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        encoder.unsigned(u64::from(self.tag()))
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct CanonicalCBridgeFlagFingerprint([u8; 32]);

impl CanonicalCBridgeFlagFingerprint {
    pub const fn as_array(&self) -> &[u8; 32] {
        &self.0
    }
}

impl WireEncode for CanonicalCBridgeFlagFingerprint {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        encoder.bytes(&self.0)
    }
}

impl fmt::Display for CanonicalCBridgeFlagFingerprint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_hex(formatter, &self.0)
    }
}
