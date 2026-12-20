//! Host LLVM tools and target-only resources from an OHOS native SDK.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{ToolchainError, ValidatedCBridgeToolchainInvocation};

pub(crate) const TARGET: &str = "aarch64-unknown-linux-ohos";
pub(crate) const SDK_TARGET: &str = "aarch64-linux-ohos";

pub(crate) fn configure_c(command: &mut Command, sysroot: &Path) {
    command
        .args(["-target", TARGET, "-march=armv8-a", "-fno-emulated-tls"])
        .arg("--sysroot")
        .arg(sysroot);
}

pub(crate) fn configure_cxx(command: &mut Command, c: &ValidatedCBridgeToolchainInvocation) {
    if c.native_environment() == scoop_target_data::NativeEnvironment::Hmos {
        let root = c
            .native_sysroot()
            .expect("Clang sysroot")
            .parent()
            .expect("absolute native SDK sysroot");
        command
            .args(["-nostdinc++", "-isystem"])
            .arg(root.join("llvm/include/libcxx-ohos/include/c++/v1"));
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SdkLibraries {
    pub(crate) system: PathBuf,
    pub(crate) cxx: PathBuf,
    pub(crate) compiler_rt: PathBuf,
}

impl SdkLibraries {
    pub(crate) fn resolve(sysroot: &Path) -> Result<Self, ToolchainError> {
        let root = sysroot.parent().ok_or_else(|| {
            error(
                scoop_source::DiagnosticCode::E2302,
                "OHOS sysroot has no SDK parent",
            )
        })?;
        let clang = root.join("llvm/lib/clang");
        let mut candidates = std::fs::read_dir(&clang)
            .map_err(|cause| {
                error(
                    scoop_source::DiagnosticCode::E2302,
                    format!("{}: {cause}", clang.display()),
                )
            })?
            .map(|entry| entry.map(|entry| entry.path().join("lib").join(SDK_TARGET)))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
        candidates.retain(|path| path.join("libclang_rt.builtins.a").is_file());
        let [compiler_rt] = candidates.as_slice() else {
            return Err(error(
                scoop_source::DiagnosticCode::E2302,
                format!(
                    "expected one OHOS compiler-rt resource directory in {}",
                    clang.display()
                ),
            ));
        };
        Ok(Self {
            system: sysroot.join("usr/lib").join(SDK_TARGET),
            cxx: root.join("llvm/lib").join(SDK_TARGET),
            compiler_rt: compiler_rt.clone(),
        })
    }

    pub(crate) fn required(&self, path: PathBuf) -> Result<PathBuf, ToolchainError> {
        if path.is_file() {
            Ok(path)
        } else {
            Err(error(
                scoop_source::DiagnosticCode::E2302,
                format!("missing OHOS SDK input {}", path.display()),
            ))
        }
    }
}

pub(crate) fn linker_argument(path: &Path) -> OsString {
    let mut argument = OsString::from("--ld-path=");
    argument.push(path);
    argument
}

fn error(code: scoop_source::DiagnosticCode, value: impl std::fmt::Display) -> ToolchainError {
    ToolchainError::new(code, format!("HMOS toolchain: {value}"))
}

#[cfg(test)]
mod tests;
