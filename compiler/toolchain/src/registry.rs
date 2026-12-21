use crate::runtime::ValidatedRuntimeBuildProfile;
use std::path::PathBuf;

use crate::ValidatedCBridgeToolchainInvocation;
use scoop_lir::{BackendProfile, LirTargetProfile, TargetProfileId, ValidatedLirTargetSelection};

use crate::{FinalLinkOptions, ToolchainError, ValidatedFinalLinkProfile};

#[derive(Clone, Debug, Default)]
pub struct CToolchainOptions {
    pub deployment: crate::AppleDeploymentOptions,
    pub compiler: Option<PathBuf>,
    pub cxx_compiler: Option<PathBuf>,
    pub native_sysroot: Option<PathBuf>,
    pub sysroot: Option<PathBuf>,
}

/// Complete target selection resolved atomically by the shared registry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedTargetProfile {
    lir_target: ValidatedLirTargetSelection,
    backend: BackendProfile,
    c_bridge_toolchain: ValidatedCBridgeToolchainInvocation,
    runtime_build: ValidatedRuntimeBuildProfile,
    native_c: Option<PathBuf>,
    native_cxx: Option<PathBuf>,
}

impl ResolvedTargetProfile {
    /// Resolves all mutually compatible projections as one value.
    pub fn resolve(triple: &str) -> Result<Self, ToolchainError> {
        Self::resolve_with(triple, &CToolchainOptions::default())
    }

    pub fn resolve_with(triple: &str, options: &CToolchainOptions) -> Result<Self, ToolchainError> {
        crate::native_invocation::resolve(triple, options)
    }

    pub(crate) fn from_c_toolchain(
        lir_target: ValidatedLirTargetSelection,
        c_bridge_toolchain: ValidatedCBridgeToolchainInvocation,
    ) -> Result<Self, ToolchainError> {
        Ok(Self {
            lir_target,
            backend: lir_target.backend(),
            c_bridge_toolchain,
            runtime_build: ValidatedRuntimeBuildProfile::for_target(lir_target.target())?,
            native_c: None,
            native_cxx: None,
        })
    }

    pub(crate) fn with_native_drivers(mut self, c: Option<PathBuf>, cxx: Option<PathBuf>) -> Self {
        self.native_c = c;
        self.native_cxx = cxx;
        self
    }

    pub(crate) fn native_c_driver(&self) -> Option<&std::path::Path> {
        self.native_c.as_deref()
    }
    pub(crate) fn native_cxx_driver(&self) -> Option<&std::path::Path> {
        self.native_cxx.as_deref()
    }

    /// Resolves the current host through the same closed registry.
    pub fn resolve_host() -> Result<Self, ToolchainError> {
        Self::resolve(host_target_triple()?)
    }

    pub const fn id(&self) -> TargetProfileId {
        self.lir_target.target().id()
    }

    /// Returns the unique target spelling transported to the paired compiler.
    pub const fn canonical_triple(&self) -> &'static str {
        self.runtime_build.canonical_triple()
    }

    pub const fn lir_target(&self) -> LirTargetProfile {
        self.lir_target.target()
    }

    pub const fn lir_target_selection(&self) -> ValidatedLirTargetSelection {
        self.lir_target
    }

    pub fn apple_minimum_os(&self) -> Option<scoop_lir::DarwinPackedVersionV1> {
        self.c_bridge_toolchain
            .profile()
            .contract()
            .apple_minimum_os()
    }

    pub const fn backend(&self) -> BackendProfile {
        self.backend
    }

    pub const fn c_bridge_toolchain(&self) -> &ValidatedCBridgeToolchainInvocation {
        &self.c_bridge_toolchain
    }

    pub const fn runtime_build(&self) -> ValidatedRuntimeBuildProfile {
        self.runtime_build
    }

    pub fn final_link(&self) -> Result<ValidatedFinalLinkProfile, ToolchainError> {
        self.final_link_with(&FinalLinkOptions::default())
    }

    pub fn final_link_with(
        &self,
        options: &FinalLinkOptions,
    ) -> Result<ValidatedFinalLinkProfile, ToolchainError> {
        self.final_link_with_cxx(options, false)
    }

    pub fn final_link_with_cxx(
        &self,
        options: &FinalLinkOptions,
        cxx: bool,
    ) -> Result<ValidatedFinalLinkProfile, ToolchainError> {
        let cxx = cxx
            .then(|| {
                crate::ValidatedCxxToolchain::resolve_with(
                    &self.c_bridge_toolchain,
                    self.native_cxx_driver(),
                )
            })
            .transpose()?;
        ValidatedFinalLinkProfile::from_tools(self.c_bridge_toolchain.clone(), options, cxx)
    }
}

pub fn host_target_triple() -> Result<&'static str, ToolchainError> {
    Ok(current_host()?.default_target)
}

pub fn execution_error(target: &str, cause: impl std::fmt::Display) -> String {
    match current_host() {
        Ok(host) => format!("program for {target} on host {}: {cause}", host.rust_target),
        Err(host) => format!("program for {target} ({host}): {cause}"),
    }
}

fn current_host() -> Result<&'static scoop_target_data::HostDefinition, ToolchainError> {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let environment = if cfg!(target_env = "musl") {
        "musl"
    } else {
        ""
    };
    scoop_target_data::host(os, arch, environment).ok_or_else(|| {
        ToolchainError::new(
            scoop_source::DiagnosticCode::E2301,
            format!("unsupported host {arch}-{os}-{environment}"),
        )
    })
}

pub fn select_target(triple: &str) -> Result<ValidatedLirTargetSelection, ToolchainError> {
    select_compilation_target(triple)?.native().ok_or_else(|| {
        ToolchainError::new(
            scoop_source::DiagnosticCode::E2301,
            format!("target {triple:?} has no native toolchain"),
        )
    })
}

pub fn select_compilation_target(
    triple: &str,
) -> Result<scoop_lir::CompilationTarget, ToolchainError> {
    scoop_target_data::compilation_target(triple).ok_or_else(|| {
        ToolchainError::new(
            scoop_source::DiagnosticCode::E2301,
            format!("unsupported target {triple:?}"),
        )
        .with_help(
            scoop_source::DiagnosticCode::H2001,
            "use a registered complete target".to_string(),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[test]
    fn aliases_resolve_to_one_complete_profile() {
        let expected = ResolvedTargetProfile::resolve("aarch64-apple-darwin").unwrap();
        for triple in [
            "aarch64-apple-darwin",
            "arm64-apple-darwin",
            "arm64-apple-darwin25.6.0",
            "aarch64-apple-macosx14.0.0",
        ] {
            let profile = ResolvedTargetProfile::resolve(triple).unwrap();
            assert_eq!(profile, expected);
            assert_eq!(profile.id(), scoop_target_data::DARWIN_AARCH64_ID);
            assert_eq!(profile.canonical_triple(), "aarch64-apple-darwin");
            assert_eq!(
                profile.lir_target_selection(),
                scoop_target_data::DARWIN_AARCH64_LLVM_22_1
            );
            assert_eq!(
                profile.backend(),
                scoop_target_data::LLVM_22_1_DARWIN_AARCH64
            );
            assert_eq!(
                profile
                    .c_bridge_toolchain()
                    .profile()
                    .contract()
                    .canonical_triple(),
                "aarch64-apple-darwin"
            );
            let flags = profile.runtime_build().runtime_c_flags();
            for expected in [
                "-pthread",
                "-fno-omit-frame-pointer",
                "-fno-optimize-sibling-calls",
                "-DSCOOP_RUNTIME_MODULES=1",
                "-DSCOOP_DARWIN_AARCH64_FLOAT=1",
                "-DSCOOP_PLATFORM_METADATA_IMAGE_OPS=scoop_macho_metadata_image_ops",
                "-DSCOOP_PLATFORM_MAPPING_OPS=scoop_darwin_mapping_ops",
                "-DSCOOP_PLATFORM_MANAGED_FRAME_OPS=scoop_darwin_aarch64_managed_frame_ops",
                "-DSCOOP_TARGET_POINTER_SIZE=8",
                "-DSCOOP_TARGET_LONG_SIZE=8",
                "-DSCOOP_PLATFORM_INLINE_GC_FORWARDING=0",
                "-DSCOOP_EH_LP_START_ENCODING=0xff",
                "-DSCOOP_EH_TTYPE_ENCODING=0x9b",
                "-DSCOOP_EH_CALL_SITE_ENCODING=0x01",
                "-DSCOOP_EH_OMITTED_TTYPE_ENCODING=0xff",
            ] {
                assert!(flags.iter().any(|flag| flag == expected), "{expected}");
            }
            assert!(profile.final_link().unwrap().linker_driver().is_absolute());
            assert!(
                profile
                    .final_link()
                    .unwrap()
                    .linker_args()
                    .contains(&"-no_deduplicate")
            );
            assert!(
                profile
                    .final_link()
                    .unwrap()
                    .system_provider()
                    .unwrap()
                    .exports()
                    .contains_key("_getpagesize")
            );
            assert_eq!(
                profile.final_link().unwrap().fingerprint().unwrap(),
                expected.final_link().unwrap().fingerprint().unwrap()
            );
        }
    }

    #[test]
    fn unsupported_targets_are_rejected() {
        for triple in [
            "arm64e-apple-darwin",
            "x86_64h-apple-darwin",
            "aarch64_be-unknown-linux-gnu",
            "aarch64-apple-ios-macabi",
            "x86_64-pc-windows-msvc",
            "x86_64-w64-windows-gnu",
            "windows-ucrt",
            "windows-msvcrt",
        ] {
            let error = ResolvedTargetProfile::resolve(triple).unwrap_err();
            assert!(error.0.contains("unsupported target"));
        }
    }

    #[test]
    fn windows_cli_names_preserve_each_native_environment() {
        for (triple, selection) in [
            (
                "x86_64-pc-windows-msvc-ucrt",
                scoop_target_data::WINDOWS_X86_64_MSVC_UCRT_LLVM_22_1,
            ),
            (
                "x86_64-w64-windows-llvm-mingw-msvcrt",
                scoop_target_data::WINDOWS_X86_64_MINGW_MSVCRT_LLVM_22_1,
            ),
            (
                "x86_64-w64-windows-llvm-mingw-ucrt",
                scoop_target_data::WINDOWS_X86_64_MINGW_UCRT_LLVM_22_1,
            ),
        ] {
            assert_eq!(select_target(triple).unwrap(), selection);
            assert_eq!(
                crate::manifest::source_target(selection.target().id())
                    .unwrap()
                    .triple,
                triple
            );
        }
        if cfg!(all(windows, target_arch = "x86_64")) {
            assert_eq!(host_target_triple().unwrap(), "x86_64-pc-windows-msvc-ucrt");
        }
    }
}
