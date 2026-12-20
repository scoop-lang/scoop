use super::*;
use crate::ValidatedCxxToolchain;

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) enum RuntimeLibraries {
    Libc,
    C {
        #[serde(with = "crate::build_record::values::path")]
        unwind_prefix: PathBuf,
    },
    Cxx(ValidatedCxxToolchain),
}

impl RuntimeLibraries {
    pub(super) fn resolve(
        target: scoop_lir::LirTargetProfile,
        options: &FinalLinkOptions,
        cxx: Option<ValidatedCxxToolchain>,
    ) -> Result<Self, ToolchainError> {
        if let Some(cxx) = cxx {
            return Ok(Self::Cxx(cxx));
        }
        if target.exception_model() == scoop_lir::TargetExceptionModelV1::Explicit {
            return Ok(Self::Libc);
        }
        let prefix = crate::selected_unwind_prefix(
            target,
            options.sysroot.as_deref(),
            options.unwind_prefix.as_deref(),
        )?;
        let unwind_prefix = std::path::absolute(prefix)
            .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
        let archive = unwind_prefix.join("lib/libunwind.a");
        if !archive.is_file() {
            return Err(error(
                scoop_source::DiagnosticCode::E2302,
                format!("missing LLVM unwind archive {}", archive.display()),
            )
            .with_help(
                scoop_source::DiagnosticCode::H2301,
                format!(
                    "run python3 scripts/build_target.py --part target-native --sysroot sysroot --target {}",
                    target.contract().canonical_triple()
                ),
            ));
        }
        Ok(Self::C { unwind_prefix })
    }

    pub(super) fn cxx(&self) -> bool {
        matches!(self, Self::Cxx(_))
    }

    pub(super) fn command(&self, startup: &ValidatedCBridgeToolchainInvocation) -> Command {
        match self {
            Self::Libc | Self::C { .. } => startup.driver_command(),
            Self::Cxx(cxx) => cxx.command(startup),
        }
    }

    pub(super) fn unwind_prefix(&self) -> Option<&Path> {
        match self {
            Self::C { unwind_prefix, .. } => Some(unwind_prefix),
            Self::Cxx(_) | Self::Libc => None,
        }
    }
}
