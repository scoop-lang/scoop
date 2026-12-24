use scoop_identity::TargetProfileId;
use scoop_lir::{LirTargetProfile, TargetArchitecture, ValidatedLirTargetSelection};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetOs {
    Darwin,
    Ios,
    Linux,
    Hmos,
    Android,
    Windows,
    Wasi,
}

impl TargetOs {
    pub const fn source_name(self) -> &'static str {
        match self {
            Self::Darwin => "darwin",
            Self::Ios => "ios",
            Self::Linux => "linux",
            Self::Hmos => "hmos",
            Self::Android => "android",
            Self::Windows => "windows",
            Self::Wasi => "wasi",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeEnvironment {
    Darwin,
    LinuxGnu,
    LinuxMusl,
    Hmos,
    Android,
    MicrosoftUcrt,
    LlvmMingwMsvcrt,
    LlvmMingwUcrt,
    Wasi,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FinalLinkProfile {
    Darwin,
    Linux,
    Hmos,
    Android,
    Windows,
    Wasi,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeploymentProfile {
    Apple(crate::ApplePlatform),
    Linux,
    Hmos,
    Android,
    Windows,
    Wasi,
}

impl FinalLinkProfile {
    pub const fn source_name(self) -> &'static str {
        match self {
            Self::Darwin => "darwin",
            Self::Linux => "linux",
            Self::Hmos => "hmos",
            Self::Android => "android",
            Self::Windows => "windows",
            Self::Wasi => "wasi",
        }
    }

    pub const fn is_windows(self) -> bool {
        matches!(self, Self::Windows)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataModel {
    Ilp32,
    Lp64,
    Llp64,
}

impl DataModel {
    pub const fn c_long_size_bytes(self) -> u8 {
        match self {
            Self::Lp64 => 8,
            Self::Llp64 | Self::Ilp32 => 4,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodegenTuning {
    Generic,
    DarwinAarch64,
    LinuxAarch64,
    X86_64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeTuning {
    OutOfLineGcForwarding,
    InlineGcForwarding,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TargetDefinition {
    pub data_model: DataModel,
    pub selection: ValidatedLirTargetSelection,
    pub aliases: &'static [&'static str],
    pub versioned_aliases: &'static [&'static str],
    pub os: TargetOs,
    pub architecture: TargetArchitecture,
    pub env: &'static str,
    pub llvm_triple: &'static str,
    pub deployment: DeploymentProfile,
    pub native_environment: NativeEnvironment,
    pub final_link: FinalLinkProfile,
    pub c_bridge_profile: &'static str,
    pub native_rust_target: &'static str,
    pub tuning: CodegenTuning,
    pub runtime_tuning: RuntimeTuning,
}

/// Location of the mutator state accessed by both C and generated code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MutatorStorage {
    ThreadLocal,
    Single,
}

impl TargetDefinition {
    pub const fn mutator_storage(self) -> MutatorStorage {
        match self.os {
            TargetOs::Wasi => MutatorStorage::Single,
            TargetOs::Darwin
            | TargetOs::Ios
            | TargetOs::Linux
            | TargetOs::Hmos
            | TargetOs::Android
            | TargetOs::Windows => MutatorStorage::ThreadLocal,
        }
    }

    pub const fn canonical(self) -> &'static str {
        self.selection.target().contract().canonical_triple()
    }

    pub const fn source_os(self) -> &'static str {
        self.os.source_name()
    }

    pub const fn apple_platform(self) -> Option<crate::ApplePlatform> {
        match self.deployment {
            DeploymentProfile::Apple(platform) => Some(platform),
            DeploymentProfile::Wasi
            | DeploymentProfile::Linux
            | DeploymentProfile::Hmos
            | DeploymentProfile::Android
            | DeploymentProfile::Windows => None,
        }
    }

    pub const fn source_arch(self) -> &'static str {
        match self.architecture {
            TargetArchitecture::Aarch64 => "aarch64",
            TargetArchitecture::X86_64 => "x86_64",
            TargetArchitecture::Armv7 => "armv7",
            TargetArchitecture::Wasm32 => "wasm32",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostDefinition {
    pub os: &'static str,
    pub arch: &'static str,
    pub environment: &'static str,
    pub system: &'static str,
    pub machines: &'static [&'static str],
    pub rust_target: &'static str,
    pub default_target: &'static str,
    pub distribution_targets: &'static [&'static str],
}

const fn target_id(name: &str, version: u32) -> TargetProfileId {
    match TargetProfileId::new(name, version) {
        Ok(id) => id,
        Err(_) => panic!("invalid registered target identity"),
    }
}

include!(concat!(env!("OUT_DIR"), "/catalog.rs"));

const WASM_GC_TARGETS: &[scoop_lir::wasm::GcTarget] = &[WASM32_GC];

pub fn wasm_gc_target(id: TargetProfileId) -> Option<scoop_lir::wasm::GcTarget> {
    WASM_GC_TARGETS
        .iter()
        .copied()
        .find(|target| target.id == id)
}

pub fn compilation_targets() -> impl Iterator<Item = scoop_lir::CompilationTarget> {
    TARGETS
        .iter()
        .map(|t| t.selection.into())
        .chain(WASM_GC_TARGETS.iter().copied().map(Into::into))
}

pub fn compilation_target(name: &str) -> Option<scoop_lir::CompilationTarget> {
    WASM_GC_TARGETS
        .iter()
        .copied()
        .find(|t| t.canonical == name)
        .map(Into::into)
        .or_else(|| named_target(name).map(|t| t.selection.into()))
}

pub fn named_target(name: &str) -> Option<TargetDefinition> {
    TARGETS.iter().copied().find(|target| {
        target.canonical() == name
            || target.aliases.contains(&name)
            || target.versioned_aliases.iter().any(|prefix| {
                name.strip_prefix(prefix).is_some_and(|suffix| {
                    suffix.is_empty()
                        || suffix.trim_start_matches('.').split('.').all(|part| {
                            !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit())
                        })
                })
            })
    })
}

pub fn host(os: &str, arch: &str, environment: &str) -> Option<&'static HostDefinition> {
    HOSTS
        .iter()
        .find(|host| host.os == os && host.arch == arch && host.environment == environment)
}

pub const fn selection(id: TargetProfileId) -> Option<ValidatedLirTargetSelection> {
    match definition(id) {
        Some(target) => Some(target.selection),
        None => None,
    }
}

pub const fn layout(id: TargetProfileId) -> Option<LirTargetProfile> {
    match definition(id) {
        Some(target) => Some(target.selection.target()),
        None => None,
    }
}

#[cfg(test)]
mod tests;
