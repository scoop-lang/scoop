//! Clang driver discovery and C header probe for cross SDKs.
use crate::native_driver::macro_number;
use crate::{CToolchainOptions, ToolchainError, ValidatedCBridgeToolchainInvocation};
use object::{Object, ObjectKind};
use scoop_lir::{ClangCompilerIdentityV1, LirTargetProfile};
use scoop_process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub(crate) fn llvm_tool(name: &str, explicit: Option<&Path>) -> Result<PathBuf, ToolchainError> {
    let executable = crate::host_executable_name(name);
    let bundled = crate::paths::bundled_llvm_tool(name)?;
    let development = std::env::var_os("LLVM_SYS_231_PREFIX")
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
                "cannot open target sysroot {}: {cause}; provide --native-sysroot or install the target SDK",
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
    let wasi = is_wasi(target);
    let probe = if wasi {
        let preview = scoop_target_data::definition(target.id())
            .expect("registered target")
            .env;
        format!(
            r#"
#if __has_include(<wasi/version.h>)
#include <wasi/version.h>
// Clang also predefines its target preview. A conflicting SDK can therefore
// leave both the requested macro and a different preview macro defined.
#if !defined(__wasi{preview}__) || (defined(__wasip1__) + defined(__wasip2__) + defined(__wasip3__)) != 1
#error wrong WASI headers for {preview}
#endif
#endif
{WASI_PROBE}"#
        )
    } else {
        let required = if target == scoop_target_data::ANDROID_AARCH64 {
            "!defined(__ANDROID__) || __ANDROID_API__ != 30"
        } else {
            "!defined(__OHOS__)"
        };
        format!(
            "#if {required}\n#error wrong mobile SDK for {}\n#endif\n{PROBE}",
            target.contract().canonical_triple()
        )
    };
    std::fs::write(&source, probe)
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?;
    let mut command = Command::new(&driver);
    command
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .env("TZ", "UTC")
        .env("PATH", &search_path)
        .env("TMPDIR", temporary.path());
    if let Some(root) = &system_root {
        command.env("SystemRoot", root);
    }
    configure_c(target, &mut command, &sysroot);
    let macros = command
        .args(["-dM", "-E", "-x", "c"])
        .arg(&source)
        .stdin(Stdio::null())
        .scoop_output()
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2202, cause))?;
    if !macros.status.success() {
        return Err(error(
            scoop_source::DiagnosticCode::E2303,
            format!(
                "C headers for {}: {}",
                target.contract().canonical_triple(),
                String::from_utf8_lossy(&macros.stderr).trim()
            ),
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
    let profile = scoop_target_data::clang_sysroot_c_bridge_profile(target, compiler)
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2303, cause))?;
    let invocation = ValidatedCBridgeToolchainInvocation::new_clang_sysroot(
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
    if wasi {
        if !bytes.starts_with(b"\0asm\x01\0\0\0") {
            return Err(error(
                scoop_source::DiagnosticCode::E2303,
                "Clang did not emit a Wasm object",
            ));
        }
        return Ok(invocation);
    }
    let object = object::File::parse(bytes.as_slice())
        .map_err(|cause| error(scoop_source::DiagnosticCode::E2303, cause))?;
    if object.architecture() != object::Architecture::Aarch64
        || object.format() != object::BinaryFormat::Elf
        || object.kind() != ObjectKind::Relocatable
        || !object.is_little_endian()
        || !object.is_64()
        || object.symbol_by_name("scoop_mobile_probe").is_none()
    {
        return Err(error(
            scoop_source::DiagnosticCode::E2303,
            "Clang did not produce the selected ARM64 ELF C object",
        ));
    }
    Ok(invocation)
}

const PROBE: &str = "#include <stdint.h>\n#include <stdlib.h>\n#include <limits.h>\n\
#if !defined(__aarch64__) || !defined(__clang__)\n\
#error ARM64 Clang is required\n#endif\n\
_Static_assert(CHAR_BIT == 8 && sizeof(void *) == 8 && sizeof(long) == 8, \"LP64 required\");\n\
int scoop_mobile_probe(void) { return 0; }\n";

const WASI_PROBE: &str = "#include <stdint.h>\n#include <stdlib.h>\n#ifndef __wasi__\n#error WASI required\n#endif\n_Static_assert(sizeof(void*)==4 && sizeof(long)==4, \"ILP32 required\");\nint scoop_wasi_probe(void){return 0;}\n";

fn error(code: scoop_source::DiagnosticCode, value: impl std::fmt::Display) -> ToolchainError {
    ToolchainError::new(code, format!("Clang SDK: {value}"))
}
fn is_wasi(target: LirTargetProfile) -> bool {
    scoop_target_data::definition(target.id())
        .is_some_and(|t| t.native_environment == scoop_target_data::NativeEnvironment::Wasi)
}

pub(crate) fn configure_c(target: LirTargetProfile, command: &mut Command, root: &Path) {
    if is_wasi(target) {
        command
            .arg(format!("--target={}", target.contract().canonical_triple()))
            .arg("--sysroot")
            .arg(root);
    } else {
        let triple = scoop_target_data::definition(target.id())
            .expect("registered target")
            .llvm_triple;
        command
            .args(["-target", triple, "-march=armv8-a", "-fno-emulated-tls"])
            .arg("--sysroot")
            .arg(root);
    }
}
