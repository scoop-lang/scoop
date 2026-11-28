//! Host LLVM tools and target-only resources from an OHOS native SDK.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use object::{Object, ObjectKind};
use scoop_lir::{ClangCompilerIdentityV1, LirTargetProfile};
use scoop_process::CommandExt;

use crate::native_driver::macro_number;
use crate::{CToolchainOptions, ToolchainError, ValidatedCBridgeToolchainInvocation};

pub(crate) const TARGET: &str = "aarch64-unknown-linux-ohos";
pub(crate) const SDK_TARGET: &str = "aarch64-linux-ohos";

pub(crate) fn llvm_tool(name: &str, explicit: Option<&Path>) -> Result<PathBuf, ToolchainError> {
    let executable = crate::host_executable_name(name);
    let bundled = crate::linux_c::bundled_llvm_tool(name)?;
    let development = std::env::var_os("LLVM_SYS_221_PREFIX")
        .map(|prefix| PathBuf::from(prefix).join("bin").join(&executable));
    let default = std::iter::once(bundled)
        .chain(development)
        .find(|path| path.is_file());
    crate::paths::find_program(
        explicit
            .or(default.as_deref())
            .map_or(executable.as_ref(), Path::as_os_str),
        &std::env::var_os("PATH").unwrap_or_default(),
    )
}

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
            .expect("HMOS sysroot")
            .parent()
            .expect("absolute native SDK sysroot");
        command
            .args(["-nostdinc++", "-isystem"])
            .arg(root.join("llvm/include/libcxx-ohos/include/c++/v1"));
    }
}

pub(crate) fn resolve(
    target: LirTargetProfile,
    options: &CToolchainOptions,
) -> Result<ValidatedCBridgeToolchainInvocation, ToolchainError> {
    let sysroot = match &options.native_sysroot {
        Some(path) => path.clone(),
        None => {
            let scoop = crate::configured_sysroot_root(options.sysroot.clone())?;
            crate::target_library_root(&scoop, target).join("native/sysroot")
        }
    };
    let sysroot = dunce::canonicalize(&sysroot).map_err(|cause| {
        error(
            scoop_source::DiagnosticCode::E2302,
            format!(
                "cannot open OHOS sysroot {}: {cause}; provide --native-sysroot <native SDK>/sysroot or install the HMOS target native resources",
                sysroot.display()
            ),
        )
    })?;
    let driver = llvm_tool("clang", options.compiler.as_deref())?;
    let search_path = std::env::var_os("PATH").unwrap_or_default();
    let system_root = std::env::var_os("SystemRoot");
    let temporary =
        tempfile::tempdir().map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
    let source = temporary.path().join("probe.c");
    let output = temporary.path().join("probe.o");
    std::fs::write(&source, PROBE)
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
    let mut command = Command::new(&driver);
    command
        .env_clear()
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .env("TZ", "UTC")
        .env("PATH", &search_path)
        .env("TMPDIR", temporary.path());
    if let Some(root) = &system_root {
        command.env("SystemRoot", root);
    }
    configure_c(&mut command, &sysroot);
    let macros = command
        .args(["-dM", "-E", "-x", "c"])
        .arg(&source)
        .stdin(Stdio::null())
        .scoop_output()
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2202, cause))?;
    if !macros.status.success() {
        return Err(error(
            scoop_source::DiagnosticCode::E2303,
            String::from_utf8_lossy(&macros.stderr).trim(),
        ));
    }
    let text = std::str::from_utf8(&macros.stdout)
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2303, cause))?;
    let compiler = ClangCompilerIdentityV1::new(
        [
            macro_number(text, "__clang_major__")?,
            macro_number(text, "__clang_minor__")?,
            macro_number(text, "__clang_patchlevel__")?,
        ],
        scoop_wire::sha256(&macros.stdout),
    );
    let profile = scoop_target_data::hmos_c_bridge_profile(target, compiler)
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2303, cause))?;
    let invocation = ValidatedCBridgeToolchainInvocation::new_hmos(
        target,
        profile,
        driver,
        sysroot,
        search_path,
        system_root,
    )
    .map_err(|cause| error(scoop_source::DiagnosticCode::E2303, cause))?;
    invocation.compile_object(&source, &output)?;
    let bytes = std::fs::read(&output)
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
    let object = object::File::parse(bytes.as_slice())
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2303, cause))?;
    if object.architecture() != object::Architecture::Aarch64
        || object.format() != object::BinaryFormat::Elf
        || object.kind() != ObjectKind::Relocatable
        || !object.is_little_endian()
        || !object.is_64()
        || object.symbol_by_name("scoop_hmos_probe").is_none()
    {
        return Err(error(
            scoop_source::DiagnosticCode::E2303,
            "Clang did not produce the selected ARM64 ELF C object",
        ));
    }
    Ok(invocation)
}

const PROBE: &str = "#include <stdint.h>\n#include <stdlib.h>\n#include <limits.h>\n\
#if !defined(__OHOS__) || !defined(__aarch64__) || !defined(__clang__)\n\
#error OHOS ARM64 Clang is required\n#endif\n\
_Static_assert(CHAR_BIT == 8 && sizeof(void *) == 8 && sizeof(long) == 8, \"LP64 required\");\n\
int scoop_hmos_probe(void) { return 0; }\n";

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
