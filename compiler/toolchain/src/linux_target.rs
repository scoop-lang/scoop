//! Linux libc and driver defaults. CPU and calling convention come from the target.
use scoop_lir::TargetProfileId;
use scoop_target_data::NativeEnvironment;

use crate::ToolchainError;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LinuxLibc {
    Gnu,
    Musl,
}

impl LinuxLibc {
    pub(crate) fn default_c_driver(self) -> &'static str {
        match self {
            Self::Gnu => "gcc",
            Self::Musl => "musl-gcc",
        }
    }

    pub(crate) fn header_probe(self) -> &'static str {
        match self {
            Self::Gnu => "#ifndef __GLIBC__\n#error glibc target requires glibc headers\n#endif\n",
            Self::Musl => "#ifdef __GLIBC__\n#error musl target cannot use glibc headers\n#endif\n",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LinuxTarget {
    pub(crate) libc: LinuxLibc,
}

impl LinuxTarget {
    pub(crate) fn select(target: TargetProfileId) -> Result<Self, ToolchainError> {
        let definition = scoop_target_data::definition(target).ok_or_else(|| {
            ToolchainError::new(
                scoop_source::DiagnosticCode::E2301,
                "unknown Linux target".into(),
            )
        })?;
        if definition.os != scoop_target_data::TargetOs::Linux {
            return Err(ToolchainError::new(
                scoop_source::DiagnosticCode::E2301,
                "Linux toolchain requires a Linux target".into(),
            ));
        }
        let libc = match definition.native_environment {
            NativeEnvironment::LinuxGnu => LinuxLibc::Gnu,
            NativeEnvironment::LinuxMusl => LinuxLibc::Musl,
            _ => {
                return Err(ToolchainError::new(
                    scoop_source::DiagnosticCode::E2301,
                    "Linux toolchain requires a Linux target".into(),
                ));
            }
        };
        Ok(Self { libc })
    }
}

#[cfg(all(test, target_os = "linux"))]
pub(crate) fn native_test_targets() -> [scoop_target_data::TargetDefinition; 2] {
    ["gnu", "musl"].map(|libc| {
        let triple = format!("{}-unknown-linux-{libc}", std::env::consts::ARCH);
        scoop_target_data::named_target(&triple).expect("native Linux test target")
    })
}
