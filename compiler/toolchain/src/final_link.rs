//! Native final-link toolchains; artifact consumers do not load LLVM.
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::ValidatedCBridgeToolchainInvocation;
use scoop_lir::{LirTargetProfile, TargetProfileId};
use scoop_wire::{Digest256, Encoder, WireEncode, domain_separated_cbor_hash};

use crate::{CToolchainOptions, ResolvedTargetProfile, SystemProvider, ToolchainError};

fn selected_final_link(
    target: LirTargetProfile,
) -> Result<scoop_target_data::FinalLinkProfile, ToolchainError> {
    scoop_target_data::definition(target.id())
        .filter(|definition| definition.selection.target() == target)
        .map(|definition| definition.final_link)
        .ok_or_else(|| {
            error(
                scoop_source::DiagnosticCode::E2301,
                "the selected target has no final-link profile",
            )
        })
}

mod darwin;
mod elf;
mod linux;
mod mobile_elf;
mod output;
#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod shared_tests;
mod wasi;
mod windows;
pub use darwin::DarwinFinalLinkProfile;
pub use elf::ElfLinkInputs;
pub use linux::LinuxFinalLinkProfile;
pub use mobile_elf::MobileElfFinalLinkProfile;
pub use output::FinalOutputKind;
use output::OutputConfiguration;
pub use wasi::WasiFinalLinkProfile;
pub use windows::WindowsFinalLinkProfile;

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum LinkMode {
    Static,
    Dynamic,
}

#[derive(Clone, Debug, Default)]
pub struct FinalLinkOptions {
    /// Independent deployment inputs, excluded from the link key.
    pub web_resources: Vec<PathBuf>,
    /// Final native product selected by the root entry kind.
    pub output_kind: FinalOutputKind,
    /// Override the install name of a Darwin shared library.
    pub install_name: Option<String>,
    /// Override the SONAME of an ELF shared library.
    pub soname: Option<String>,
    /// Darwin/HMOS/Android LLD, Windows linker or WASI command linker, independently of the native producer.
    pub linker: Option<PathBuf>,
    pub sysroot: Option<PathBuf>,
    pub unwind_prefix: Option<PathBuf>,
    /// Swift runtime and compatibility resources for native Swift inputs.
    pub swift_toolchain: Option<PathBuf>,
    pub mode: Option<LinkMode>,
    /// Retain the ordinary symbol table in the final native output.
    pub keep_symbols: bool,
    /// Extract existing object debug information into a platform debug file.
    pub emit_debug_file: bool,
    /// Capture program exception/trap stacks; source builds default by profile.
    pub enable_stack_trace: Option<bool>,
}

impl FinalLinkOptions {
    pub fn requires_native_linker(&self) -> bool {
        self.unwind_prefix.is_some()
            || self.swift_toolchain.is_some()
            || self.linker.is_some()
            || self.mode.is_some()
            || self.keep_symbols
            || self.emit_debug_file
            || self.enable_stack_trace == Some(true)
            || self.soname.is_some()
            || self.install_name.is_some()
    }

    pub fn stack_trace_enabled(&self, optimization: scoop_lir::OptimizationMode) -> bool {
        self.enable_stack_trace
            .unwrap_or(optimization == scoop_lir::OptimizationMode::Debug)
    }

    fn native_roots(&self, target: LirTargetProfile) -> Result<Vec<PathBuf>, ToolchainError> {
        let sysroot = crate::configured_sysroot_root(self.sysroot.clone())?;
        let root = crate::target_library_root(
            &std::path::absolute(sysroot)
                .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?,
            target,
        );
        Ok(vec![root.clone(), root.join("openssl/lib")])
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ValidatedFinalLinkProfile {
    Darwin(DarwinFinalLinkProfile),
    Linux(LinuxFinalLinkProfile),
    MobileElf(MobileElfFinalLinkProfile),
    Wasi(WasiFinalLinkProfile),
    Windows(WindowsFinalLinkProfile),
}

impl ValidatedFinalLinkProfile {
    pub fn resolve(triple: &str) -> Result<Self, ToolchainError> {
        Self::resolve_with(
            triple,
            &CToolchainOptions::default(),
            &FinalLinkOptions::default(),
        )
    }

    pub fn resolve_with(
        triple: &str,
        c_toolchain: &CToolchainOptions,
        options: &FinalLinkOptions,
    ) -> Result<Self, ToolchainError> {
        let target = ResolvedTargetProfile::resolve_with(triple, c_toolchain)?;
        target.final_link_with(options)
    }

    pub(crate) fn from_tools(
        startup: ValidatedCBridgeToolchainInvocation,
        options: &FinalLinkOptions,
        cxx: Option<crate::ValidatedCxxToolchain>,
    ) -> Result<Self, ToolchainError> {
        if !options.web_resources.is_empty() {
            return Err(error(
                scoop_source::DiagnosticCode::E2001,
                "--web-resource requires a mixed Wasm application",
            ));
        }
        let final_link = selected_final_link(startup.target())?;
        if options.linker.is_some() && final_link == scoop_target_data::FinalLinkProfile::Linux {
            return Err(error(
                scoop_source::DiagnosticCode::E2001,
                "--linker selects a Darwin or Windows final linker",
            ));
        }
        let native_roots = options.native_roots(startup.target())?;
        match final_link {
            scoop_target_data::FinalLinkProfile::Darwin => {
                if options.mode == Some(LinkMode::Static) || options.unwind_prefix.is_some() {
                    return Err(error(
                        scoop_source::DiagnosticCode::E2001,
                        "Darwin uses dynamic libSystem unwinding; static mode and an unwind prefix are not applicable",
                    ));
                }
                DarwinFinalLinkProfile::from_startup(startup, options, cxx, native_roots)
                    .map(Self::Darwin)
            }
            scoop_target_data::FinalLinkProfile::Linux => {
                LinuxFinalLinkProfile::resolve(startup, options, cxx, native_roots).map(Self::Linux)
            }
            scoop_target_data::FinalLinkProfile::Wasi => {
                WasiFinalLinkProfile::resolve(startup, options, cxx, native_roots).map(Self::Wasi)
            }
            scoop_target_data::FinalLinkProfile::Hmos
            | scoop_target_data::FinalLinkProfile::Android => {
                MobileElfFinalLinkProfile::resolve(startup, options, cxx, native_roots)
                    .map(Self::MobileElf)
            }
            scoop_target_data::FinalLinkProfile::Windows => {
                WindowsFinalLinkProfile::resolve(startup, options, cxx).map(Self::Windows)
            }
        }
    }

    pub fn id(&self) -> TargetProfileId {
        self.startup_toolchain().profile().contract().target().id()
    }

    pub fn output_kind(&self) -> FinalOutputKind {
        match self {
            Self::Darwin(profile) => profile.data.output.kind(),
            Self::Linux(profile) => profile.data.output.kind(),
            Self::MobileElf(profile) => profile.data.output.kind(),
            Self::Wasi(_) => FinalOutputKind::Executable,
            Self::Windows(profile) => profile.data.output.kind(),
        }
    }

    pub fn default_library_roots(&self) -> &[PathBuf] {
        match self {
            Self::Darwin(profile) => &profile.data.native_roots,
            Self::Linux(profile) => &profile.data.native_roots,
            Self::MobileElf(profile) => &profile.data.native_roots,
            Self::Wasi(profile) => &profile.native_roots,
            Self::Windows(profile) => &profile.data.native_roots,
        }
    }

    pub fn elf_inputs(&self) -> Option<ElfLinkInputs<'_>> {
        match self {
            Self::Linux(profile) => Some(profile.elf_inputs()),
            Self::MobileElf(profile) => Some(profile.elf_inputs()),
            Self::Darwin(_) | Self::Wasi(_) | Self::Windows(_) => None,
        }
    }

    pub fn cxx(&self) -> bool {
        match self {
            Self::Darwin(profile) => profile.cxx(),
            Self::Linux(profile) => profile.cxx(),
            Self::MobileElf(profile) => profile.cxx(),
            Self::Wasi(_) => false,
            Self::Windows(profile) => profile.cxx(),
        }
    }

    pub fn target(&self) -> LirTargetProfile {
        self.startup_toolchain().target()
    }

    pub fn canonical_triple(&self) -> &'static str {
        self.target().contract().canonical_triple()
    }

    pub fn startup_toolchain(&self) -> &ValidatedCBridgeToolchainInvocation {
        match self {
            Self::Darwin(profile) => profile.startup_toolchain(),
            Self::Linux(profile) => profile.startup_toolchain(),
            Self::MobileElf(profile) => profile.startup_toolchain(),
            Self::Wasi(profile) => &profile.startup,
            Self::Windows(profile) => profile.startup_toolchain(),
        }
    }

    pub fn linker_driver(&self) -> &Path {
        match self {
            Self::Darwin(profile) => profile.linker_driver(),
            Self::Linux(profile) => profile.linker_driver(),
            Self::MobileElf(profile) => profile.linker_driver(),
            Self::Wasi(profile) => &profile.linker,
            Self::Windows(profile) => profile.linker_driver(),
        }
    }

    pub fn linker_args(&self) -> Vec<&'static str> {
        match self {
            Self::Darwin(profile) => profile.linker_args(),
            Self::Linux(profile) => profile.linker_args(),
            Self::MobileElf(profile) => profile.linker_args(),
            Self::Wasi(profile) => profile.flags(),
            Self::Windows(profile) => profile.linker_args(),
        }
    }

    pub fn system_provider(&self) -> Result<&SystemProvider, ToolchainError> {
        match self {
            Self::Darwin(profile) => Ok(profile.system_provider()),
            Self::Linux(_) | Self::MobileElf(_) | Self::Wasi(_) | Self::Windows(_) => Err(error(
                scoop_source::DiagnosticCode::E2001,
                "this target uses native CRT/libc inputs, not Darwin system stubs",
            )),
        }
    }

    pub fn linker_system_requirements(&self) -> &'static [&'static str] {
        match self {
            Self::Darwin(profile) => profile.linker_system_requirements(),
            Self::Linux(_) | Self::MobileElf(_) | Self::Wasi(_) | Self::Windows(_) => &[],
        }
    }

    pub fn command(&self, scratch: &Path, output: &Path) -> Result<Command, ToolchainError> {
        match self {
            Self::Darwin(profile) => profile.command(
                profile
                    .startup_toolchain()
                    .sdk_root()
                    .map_err(|cause| error(scoop_source::DiagnosticCode::ICE2201, cause))?,
                scratch,
                output,
            ),
            Self::Linux(profile) => profile.command(scratch, output),
            Self::MobileElf(profile) => profile.command(scratch, output),
            Self::Wasi(profile) => Ok(profile.command(scratch, output)),
            Self::Windows(profile) => profile.command(scratch, output),
        }
    }

    pub fn fingerprint(&self) -> Result<Digest256, ToolchainError> {
        domain_separated_cbor_hash("scoop-final-link-profile-v3", self)
            .map_err(|cause| error(scoop_source::DiagnosticCode::ICE2201, cause))
    }
}

impl WireEncode for ValidatedFinalLinkProfile {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        match self {
            Self::Darwin(profile) => profile.encode(encoder),
            Self::Linux(profile) => profile.encode(encoder),
            Self::MobileElf(profile) => profile.encode(encoder),
            Self::Wasi(profile) => profile.encode(encoder),
            Self::Windows(profile) => profile.encode(encoder),
        }
    }
}

impl ValidatedCBridgeToolchainInvocation {
    /// Ask the selected C driver for the compiler runtime for this deployment.
    pub(crate) fn compiler_builtins_archive(&self) -> Result<PathBuf, crate::ToolchainError> {
        use scoop_process::CommandExt;
        let output = self
            .driver_command()
            .arg("-print-libgcc-file-name")
            .scoop_output()
            .map_err(|cause| error(scoop_source::DiagnosticCode::E2302, cause))?;
        if !output.status.success() {
            return Err(error(
                scoop_source::DiagnosticCode::E2302,
                format!(
                    "cannot locate compiler builtins: {}",
                    String::from_utf8_lossy(&output.stderr)
                ),
            ));
        }
        let path = std::str::from_utf8(&output.stdout)
            .map_err(|cause| error(scoop_source::DiagnosticCode::E2302, cause))?;
        Ok(PathBuf::from(path.trim_end()))
    }
}

fn error(code: scoop_source::DiagnosticCode, value: impl std::fmt::Display) -> ToolchainError {
    ToolchainError::new(code, format!("final-link toolchain: {value}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use scoop_lir::OptimizationMode::{Debug, Release};

    #[test]
    fn stack_trace_defaults_follow_profile_and_allow_explicit_overrides() {
        let mut options = FinalLinkOptions::default();
        assert!(options.stack_trace_enabled(Debug));
        assert!(!options.stack_trace_enabled(Release));
        for enabled in [false, true] {
            options.enable_stack_trace = Some(enabled);
            assert_eq!(options.stack_trace_enabled(Debug), enabled);
            assert_eq!(options.stack_trace_enabled(Release), enabled);
        }
    }

    #[test]
    fn current_targets_select_final_link_from_the_catalog() {
        for (targets, expected) in [
            (
                &[
                    scoop_target_data::DARWIN_AARCH64,
                    scoop_target_data::DARWIN_X86_64,
                ][..],
                scoop_target_data::FinalLinkProfile::Darwin,
            ),
            (
                &[
                    scoop_target_data::LINUX_X86_64_GNU,
                    scoop_target_data::LINUX_X86_64_MUSL,
                ][..],
                scoop_target_data::FinalLinkProfile::Linux,
            ),
            (
                &[
                    scoop_target_data::WINDOWS_X86_64_MSVC_UCRT,
                    scoop_target_data::WINDOWS_X86_64_MINGW_MSVCRT,
                    scoop_target_data::WINDOWS_X86_64_MINGW_UCRT,
                ][..],
                scoop_target_data::FinalLinkProfile::Windows,
            ),
        ] {
            for target in targets {
                assert_eq!(selected_final_link(*target).unwrap(), expected);
            }
        }
    }
}
