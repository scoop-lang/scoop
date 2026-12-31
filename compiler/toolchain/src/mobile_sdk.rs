//! Host LLVM tools and target-only resources from the OHOS SDK or Android NDK.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{ToolchainError, ValidatedCBridgeToolchainInvocation};

#[cfg(test)]
pub(crate) const TARGET: &str = "aarch64-unknown-linux-ohos";
pub(crate) const SDK_TARGET: &str = "aarch64-linux-ohos";

pub(crate) fn configure_cxx(command: &mut Command, c: &ValidatedCBridgeToolchainInvocation) {
    use scoop_target_data::NativeEnvironment;
    let include = match c.native_environment() {
        NativeEnvironment::Android => c
            .native_sysroot()
            .expect("Android sysroot")
            .join("usr/include/c++/v1"),
        NativeEnvironment::Hmos => c
            .native_sysroot()
            .expect("OHOS sysroot")
            .parent()
            .expect("absolute native SDK sysroot")
            .join("llvm/include/libcxx-ohos/include/c++/v1"),
        _ => return,
    };
    command.args(["-nostdinc++", "-isystem"]).arg(include);
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct CrtObjects {
    pub(crate) start: Vec<PathBuf>,
    pub(crate) end: Vec<PathBuf>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SdkLibraries {
    pub(crate) system: PathBuf,
    pub(crate) cxx: PathBuf,
    pub(crate) builtins: PathBuf,
    pub(crate) unwind: PathBuf,
    pub(crate) program: Option<CrtObjects>,
    pub(crate) library: CrtObjects,
    pub(crate) interpreter: &'static str,
    pub(crate) options: &'static [&'static str],
}

impl SdkLibraries {
    pub(crate) fn resolve(
        c: &ValidatedCBridgeToolchainInvocation,
        executable: bool,
    ) -> Result<Self, ToolchainError> {
        let sysroot = c.native_sysroot().expect("mobile SDK sysroot");
        let root = sysroot.parent().ok_or_else(|| {
            error(
                scoop_source::DiagnosticCode::E2302,
                "mobile sysroot has no SDK parent",
            )
        })?;
        let android = c.native_environment() == scoop_target_data::NativeEnvironment::Android;
        let (clang, arch, builtins) = if android {
            (
                root.join("lib/clang"),
                "linux",
                "libclang_rt.builtins-aarch64-android.a",
            )
        } else {
            (
                root.join("llvm/lib/clang"),
                SDK_TARGET,
                "libclang_rt.builtins.a",
            )
        };
        let mut candidates = std::fs::read_dir(&clang)
            .map_err(|cause| {
                error(
                    scoop_source::DiagnosticCode::E2302,
                    format!("{}: {cause}", clang.display()),
                )
            })?
            .map(|entry| entry.map(|entry| entry.path().join("lib").join(arch)))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
        candidates.retain(|path| path.join(builtins).is_file());
        let [compiler_rt] = candidates.as_slice() else {
            return Err(error(
                scoop_source::DiagnosticCode::E2302,
                format!(
                    "expected one compiler-rt resource directory in {}",
                    clang.display()
                ),
            ));
        };
        let builtins = compiler_rt.join(builtins);
        if android {
            let cxx = sysroot.join("usr/lib/aarch64-linux-android");
            let system = cxx.join("30");
            Ok(Self {
                program: executable.then(|| CrtObjects {
                    start: vec![system.join("crtbegin_dynamic.o")],
                    end: vec![system.join("crtend_android.o")],
                }),
                library: CrtObjects {
                    start: vec![system.join("crtbegin_so.o")],
                    end: vec![system.join("crtend_so.o")],
                },
                system,
                cxx,
                builtins,
                unwind: compiler_rt.join("aarch64/libunwind.a"),
                interpreter: "/system/bin/linker64",
                options: &[
                    "-nostdlib",
                    "-Wl,-z,max-page-size=16384",
                    "-Wl,--exclude-libs,libc++_static.a:libc++abi.a:libunwind.a:libclang_rt.builtins-aarch64-android.a",
                ],
            })
        } else {
            let system = sysroot.join("usr/lib").join(SDK_TARGET);
            let cxx = root.join("llvm/lib").join(SDK_TARGET);
            let library = CrtObjects {
                start: vec![
                    system.join("crti.o"),
                    compiler_rt.join("clang_rt.crtbegin.o"),
                ],
                end: vec![compiler_rt.join("clang_rt.crtend.o"), system.join("crtn.o")],
            };
            Ok(Self {
                program: executable.then(|| {
                    let mut crt = library.clone();
                    crt.start.insert(0, system.join("Scrt1.o"));
                    crt
                }),
                library,
                system,
                unwind: cxx.join("libunwind.a"),
                cxx,
                builtins,
                interpreter: "/lib/ld-musl-aarch64.so.1",
                options: &[
                    "-nostdlib",
                    "-Wl,--exclude-libs,libc++_static.a:libc++abi.a:libunwind.a:libclang_rt.builtins.a",
                ],
            })
        }
    }
}

pub(crate) fn linker_argument(path: &Path) -> OsString {
    let mut argument = OsString::from("--ld-path=");
    argument.push(path);
    argument
}

fn error(code: scoop_source::DiagnosticCode, value: impl std::fmt::Display) -> ToolchainError {
    ToolchainError::new(code, format!("mobile ELF toolchain: {value}"))
}

#[cfg(test)]
mod tests;
