use super::*;
use std::path::Path;

mod loop_alignment;
mod producer_symbols;

#[test]
fn linked_backend_is_llvm_23_1() {
    let version = validate_linked_llvm().expect("LLVM 23.1");
    assert_eq!((version.major, version.minor), (23, 1));
}

#[test]
fn another_llvm_minor_is_rejected_structurally() {
    let error = validate_llvm_version(LlvmVersion {
        major: 22,
        minor: 1,
        patch: 0,
    })
    .expect_err("LLVM 22 must be rejected");
    assert_eq!(
        error.to_string(),
        "unsupported LLVM backend 22.1.0; Scoop requires LLVM 23.1"
    );
}

#[test]
fn selected_profile_creates_the_canonical_aarch64_machine() {
    let backend =
        ValidatedBackendProfile::for_selection(scoop_target_data::DARWIN_AARCH64_LLVM_23_1)
            .expect("qualified backend selection");
    assert_eq!(
        backend.backend_profile(),
        scoop_target_data::LLVM_23_1_DARWIN_AARCH64
    );
    assert_eq!(backend.managed_address_space(), 1);
    let machine = backend.create_target_machine().expect("target machine");
    assert_eq!(
        machine
            .get_triple()
            .as_str()
            .to_str()
            .expect("UTF-8 triple"),
        "aarch64-apple-macosx11.0.0"
    );
}

#[test]
fn darwin_x86_64_machine_matches_the_registered_layout() {
    let backend =
        ValidatedBackendProfile::for_selection(scoop_target_data::DARWIN_X86_64_LLVM_23_1).unwrap();
    let machine = backend.create_target_machine().unwrap();
    assert_eq!(
        machine.get_triple().as_str().to_str().unwrap(),
        "x86_64-apple-macosx11.0.0"
    );
    assert_eq!(
        machine
            .get_target_data()
            .get_data_layout()
            .as_str()
            .to_str()
            .unwrap(),
        "e-m:o-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"
    );
    assert_eq!(machine.get_cpu().to_str().unwrap(), "x86-64");
}

#[test]
fn target_machine_initialization_is_independent_of_target_order() {
    fn machine_signature(selection: ValidatedLirTargetSelection) -> (String, String, String) {
        let machine = ValidatedBackendProfile::for_selection(selection)
            .unwrap()
            .create_target_machine()
            .unwrap();
        (
            machine.get_triple().as_str().to_str().unwrap().into(),
            machine
                .get_target_data()
                .get_data_layout()
                .as_str()
                .to_str()
                .unwrap()
                .into(),
            machine.get_cpu().to_str().unwrap().into(),
        )
    }

    let aarch64 = scoop_target_data::DARWIN_AARCH64_LLVM_23_1;
    let x86 = scoop_target_data::LINUX_X86_64_GNU_LLVM_23_1;
    let aarch64_then_x86 = [machine_signature(aarch64), machine_signature(x86)];
    let x86_then_aarch64 = [machine_signature(x86), machine_signature(aarch64)];
    assert_eq!(aarch64_then_x86[0], x86_then_aarch64[1]);
    assert_eq!(aarch64_then_x86[1], x86_then_aarch64[0]);
    assert_eq!(
        machine::process_option_spellings(),
        [
            "--fast-isel=false",
            "--aarch64-emit-debug-tls-location",
            "--disable-tail-duplicate",
            "--tail-dup-placement=false",
            "--hints-allow-reordering=false",
            "--no-x86-call-frame-opt",
            "--x86-experimental-pref-innermost-loop-alignment=5",
        ]
    );
}

#[test]
fn native_c_pointer_representations_are_qualified() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("codegen crate is nested below the workspace root");

    let bundle_source =
        workspace.join(crate::tests::platform_support::native_platform_bundle_source());
    let bundle = std::process::Command::new("cc")
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-fsyntax-only"])
        .args(crate::tests::platform_support::native_runtime_c_flags())
        .arg(&bundle_source)
        .output()
        .expect("compile native runtime platform bundle qualification");
    assert!(
        bundle.status.success(),
        "native runtime target assertions must compile cleanly:\n{}",
        String::from_utf8_lossy(&bundle.stderr)
    );

    let binary =
        std::env::temp_dir().join(format!("scoop_target_qualification_{}", std::process::id()));
    let compile = std::process::Command::new("cc")
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror"])
        .arg(workspace.join("runtime/tests/target_qualification_test.c"))
        .arg("-o")
        .arg(&binary)
        .output()
        .expect("compile target pointer qualification test");
    assert!(
        compile.status.success(),
        "target pointer qualification test must compile cleanly:\n{}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let output = std::process::Command::new(&binary)
        .output()
        .expect("run target pointer qualification test");
    std::fs::remove_file(&binary).ok();
    assert!(
        output.status.success(),
        "target pointer qualification test failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    assert_eq!(
        String::from_utf8(output.stdout)
            .unwrap()
            .replace("\r\n", "\n"),
        "target pointer qualification tests passed\n"
    );
}

#[test]
fn unregistered_backend_identity_or_machine_configuration_is_rejected() {
    use scoop_identity::BackendProfileId;
    use scoop_lir::BackendProfileContract;
    const UNKNOWN_ID: BackendProfileId = match BackendProfileId::new("unknown-backend", 1) {
        Ok(id) => id,
        Err(_) => panic!("canonical test identity"),
    };
    const KNOWN_ID: BackendProfileId = match BackendProfileId::new("llvm-23-1-darwin-aarch64", 1) {
        Ok(id) => id,
        Err(_) => panic!("canonical test identity"),
    };
    const DIFFERENT_CPU: BackendProfileContract = BackendProfileContract {
        cpu: "other-cpu",
        ..scoop_target_data::LLVM_23_1_DARWIN_AARCH64.contract()
    };
    const INCOMPATIBLE_UNWIND_PROVIDER: BackendProfileContract = BackendProfileContract {
        unwind_provider: scoop_lir::UnwindProviderV1::LlvmLibunwindWindowsSeh,
        ..scoop_target_data::LLVM_23_1_DARWIN_AARCH64.contract()
    };
    const ORIGINAL: BackendProfileContract = scoop_target_data::LLVM_23_1_DARWIN_AARCH64.contract();
    for backend in [
        BackendProfile::new(&UNKNOWN_ID, &ORIGINAL),
        BackendProfile::new(&KNOWN_ID, &DIFFERENT_CPU),
    ] {
        let selection =
            ValidatedLirTargetSelection::new(scoop_target_data::DARWIN_AARCH64, backend);
        assert!(
            ValidatedBackendProfile::for_selection(selection)
                .unwrap_err()
                .to_string()
                .contains("unsupported target/backend contract")
        );
    }
    assert!(
        std::panic::catch_unwind(|| {
            ValidatedLirTargetSelection::new(
                scoop_target_data::DARWIN_AARCH64,
                scoop_target_data::LLVM_23_1_LINUX_X86_64,
            )
        })
        .is_err(),
        "an incompatible target/backend composition must not become a validated selection"
    );
    assert!(
        std::panic::catch_unwind(|| {
            ValidatedLirTargetSelection::new(
                scoop_target_data::DARWIN_AARCH64,
                BackendProfile::new(&KNOWN_ID, &INCOMPATIBLE_UNWIND_PROVIDER),
            )
        })
        .is_err(),
        "an incompatible exception model and unwind provider must be rejected"
    );
}

#[test]
fn canonical_unknown_target_is_not_a_codegen_registration() {
    const UNKNOWN: scoop_lir::TargetProfileId =
        match scoop_lir::TargetProfileId::new("unknown-target", 1) {
            Ok(id) => id,
            Err(_) => panic!("canonical test identity"),
        };
    let target =
        scoop_lir::LirTargetProfile::new(&UNKNOWN, scoop_target_data::DARWIN_AARCH64.description());
    let selection =
        ValidatedLirTargetSelection::new(target, scoop_target_data::LLVM_23_1_DARWIN_AARCH64);
    assert!(
        ValidatedBackendProfile::for_selection(selection)
            .unwrap_err()
            .to_string()
            .contains("unsupported target/backend")
    );
}

#[test]
fn catalog_codegen_deployment_rejects_a_different_native_platform() {
    let version = scoop_lir::DarwinPackedVersionV1::new(11 << 16).unwrap();
    let native = scoop_lir::CBridgeToolchainContractV1::new(
        scoop_target_data::LINUX_X86_64_GNU,
        scoop_lir::CBridgePlatformContractV1::Darwin {
            deployment: scoop_lir::DarwinCBridgeDeploymentContractV1::new(
                version,
                version,
                Vec::new(),
            )
            .unwrap(),
            compiler: scoop_lir::AppleClangCompilerIdentityV1::new(23, 1, 0, "test-clang").unwrap(),
        },
        scoop_lir::CanonicalCBridgeFlagContractV1::DarwinAppleClangX86_64,
    )
    .unwrap();
    let error = ValidatedBackendProfile::from_selection(
        scoop_target_data::LINUX_X86_64_GNU_LLVM_23_1,
        &native,
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "codegen deployment and native toolchain platform differ"
    );
}
