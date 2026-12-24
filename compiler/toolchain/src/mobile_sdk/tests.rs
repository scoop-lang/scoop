use super::*;
use crate::CToolchainOptions;
use crate::{FinalLinkOptions, FinalOutputKind, ResolvedTargetProfile, ValidatedFinalLinkProfile};
use object::{Object, ObjectKind, ObjectSymbol};
use scoop_lir::ClangCompilerIdentityV1;
use scoop_process::CommandExt;

#[test]
fn mobile_invocation_keeps_target_tls_sdk_and_environment_when_transported() {
    use scoop_target_data::{NativeEnvironment, TargetOs};
    for (selection, triple, os, env) in [
        (
            scoop_target_data::HMOS_AARCH64_LLVM_23_1,
            TARGET,
            TargetOs::Hmos,
            NativeEnvironment::Hmos,
        ),
        (
            scoop_target_data::ANDROID_AARCH64_LLVM_23_1,
            "aarch64-linux-android30",
            TargetOs::Android,
            NativeEnvironment::Android,
        ),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let sysroot = directory.path().join("Mobile SDK/sysroot");
        std::fs::create_dir_all(&sysroot).unwrap();
        let target = selection.target();
        let profile = scoop_target_data::clang_sysroot_c_bridge_profile(
            target,
            ClangCompilerIdentityV1::new([23, 1, 8], scoop_wire::sha256(b"test compiler")),
        )
        .unwrap();
        let invocation = ValidatedCBridgeToolchainInvocation::new_clang_sysroot(
            target,
            profile,
            directory.path().join(crate::host_executable_name("clang")),
            sysroot.clone(),
            OsString::from("test search path"),
            None,
        )
        .unwrap();
        let resolved =
            ResolvedTargetProfile::from_c_toolchain(selection, invocation.clone()).unwrap();
        let record = crate::native_invocation::ResolvedInvocation::from_target(&resolved).unwrap();
        let encoded = serde_json::to_vec(&record).unwrap();
        let decoded: crate::native_invocation::ResolvedInvocation =
            serde_json::from_slice(&encoded).unwrap();
        assert_eq!(
            decoded
                .into_target(target.contract().canonical_triple(), None)
                .unwrap(),
            resolved
        );
        let command =
            invocation.object_compilation_command(Path::new("input.c"), Path::new("output.o"));
        let arguments = command.get_args().collect::<Vec<_>>();
        assert!(arguments.contains(&std::ffi::OsStr::new(triple)));
        assert!(arguments.contains(&std::ffi::OsStr::new("-fno-emulated-tls")));
        assert!(arguments.contains(&sysroot.as_os_str()));
        assert!(arguments.contains(&std::ffi::OsStr::new("-fPIC")));
        assert_eq!(invocation.target_os(), os);
        assert_eq!(invocation.native_environment(), env);
    }
    assert!(
        scoop_target_data::clang_sysroot_c_bridge_profile(
            scoop_target_data::LINUX_AARCH64_MUSL,
            ClangCompilerIdentityV1::new([23, 1, 8], scoop_wire::sha256(b"test compiler")),
        )
        .is_err()
    );
}

#[test]
#[ignore = "requires SCOOP_HMOS_NATIVE_SYSROOT and host LLVM 23"]
fn sdk_clang_builds_cpp_shared_library_with_native_tls_and_ohos_runtime() {
    let sdk = std::env::var_os("SCOOP_HMOS_NATIVE_SYSROOT").expect("OHOS native SDK sysroot");
    sdk_cpp_shared_library(TARGET, sdk);
}

#[test]
#[ignore = "requires SCOOP_ANDROID_NATIVE_SYSROOT and host LLVM 23"]
fn sdk_clang_builds_cpp_shared_library_with_native_tls_and_android_runtime() {
    let sdk = std::env::var_os("SCOOP_ANDROID_NATIVE_SYSROOT").expect("NDK sysroot");
    sdk_cpp_shared_library("aarch64-linux-android", sdk);
}

fn sdk_cpp_shared_library(triple: &str, sdk: OsString) {
    let target = ResolvedTargetProfile::resolve_with(
        triple,
        &CToolchainOptions {
            native_sysroot: Some(sdk.into()),
            ..Default::default()
        },
    )
    .unwrap();
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("library.cpp");
    let object = directory.path().join("library.o");
    let archive = directory.path().join("libscoop_program.a");
    let library = directory.path().join("libscoop_mobile_test.so");
    std::fs::write(
        &source,
        r#"
#include <stdexcept>
#include <string>
thread_local int counter = 4;
extern "C" int scoop_app_init(const void *input, void *, void *) {
    const char *text = static_cast<const char *>(input);
    try {
        if (++counter == 5) throw std::runtime_error(text);
        return counter;
    } catch (const std::exception &error) {
        return static_cast<int>(std::string(error.what()).append(text).size());
    }
}
"#,
    )
    .unwrap();
    let cxx = crate::ValidatedCxxToolchain::resolve(target.c_bridge_toolchain()).unwrap();
    let output = cxx
        .command(target.c_bridge_toolchain())
        .args(["-std=c++20", "-O0", "-fPIC", "-c"])
        .arg(&source)
        .arg("-o")
        .arg(&object)
        .scoop_output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let bytes = std::fs::read(&object).unwrap();
    let file = object::File::parse(bytes.as_slice()).unwrap();
    assert!(
        !file
            .symbols()
            .any(|symbol| symbol.name().unwrap_or_default().starts_with("__emutls"))
    );
    let ValidatedFinalLinkProfile::MobileElf(profile) = target
        .final_link_with_cxx(
            &FinalLinkOptions {
                output_kind: FinalOutputKind::SharedLibrary,
                sysroot: Some(directory.path().to_owned()),
                ..Default::default()
            },
            true,
        )
        .unwrap()
    else {
        panic!("expected mobile ELF final link")
    };
    let output = Command::new(crate::clang_sdk::llvm_tool("llvm-ar", None).unwrap())
        .arg("rcs")
        .arg(&archive)
        .arg(&object)
        .scoop_output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut command = profile.command(directory.path(), &library).unwrap();
    command
        .arg("-Wl,--whole-archive")
        .arg(&archive)
        .arg("-Wl,--no-whole-archive");
    profile.append_system_libraries(&mut command);
    let output = command.scoop_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let bytes = std::fs::read(&library).unwrap();
    let file = object::File::parse(bytes.as_slice()).unwrap();
    assert_eq!(file.kind(), ObjectKind::Dynamic);
    assert_eq!(file.architecture(), object::Architecture::Aarch64);
    let exports = file
        .dynamic_symbols()
        .filter(|symbol| symbol.is_definition())
        .map(|symbol| symbol.name().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(exports, ["scoop_app_init"]);
    assert!(!profile.elf_inputs().include_library_rpaths);
}
