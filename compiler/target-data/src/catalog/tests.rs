use scoop_lir::NativeSymbolNormalization;

#[test]
fn hmos_has_independent_identity_and_reuses_the_aapcs64_backend() {
    let target = crate::named_target("aarch64-unknown-linux-ohos").unwrap();
    assert_eq!(
        (target.source_os(), target.source_arch(), target.env),
        ("hmos", "aarch64", "ohos")
    );
    assert_eq!(target.native_environment, crate::NativeEnvironment::Hmos);
    assert_eq!(target.final_link, crate::FinalLinkProfile::Hmos);
    assert_eq!(target.data_model.c_long_size_bytes(), 8);
    assert_eq!(
        target.selection.backend(),
        crate::LINUX_AARCH64_GNU_LLVM_23_1.backend()
    );
    assert_ne!(
        target.selection.target().id(),
        crate::LINUX_AARCH64_MUSL.id()
    );
    assert_eq!(target.llvm_triple, "aarch64-unknown-linux-ohos");
}

#[test]
fn android_arm64_uses_one_api_30_backend_for_devices_and_emulators() {
    let target = crate::named_target("aarch64-linux-android").unwrap();
    assert_eq!(
        (target.source_os(), target.source_arch(), target.env),
        ("android", "aarch64", "bionic")
    );
    assert_eq!(target.llvm_triple, "aarch64-linux-android30");
    assert_eq!(
        target.selection.backend(),
        crate::LINUX_AARCH64_GNU_LLVM_23_1.backend()
    );
    assert_ne!(target.selection.target().id(), crate::HMOS_AARCH64.id());
}

#[test]
fn backend_machine_policies_are_explicit_catalog_contracts() {
    assert_eq!(
        crate::LLVM_23_1_DARWIN_AARCH64.contract().red_zone,
        scoop_lir::BackendRedZoneV1::Enabled
    );
    for backend in [
        crate::LLVM_23_1_DARWIN_X86_64,
        crate::LLVM_23_1_LINUX_AARCH64,
        crate::LLVM_23_1_LINUX_X86_64,
        crate::LLVM_23_1_WINDOWS_X86_64,
    ] {
        assert_eq!(
            backend.contract().red_zone,
            scoop_lir::BackendRedZoneV1::Disabled
        );
    }
}

#[test]
fn spelling_and_host_selection_use_the_complete_catalog() {
    for target in crate::TARGETS {
        assert_eq!(crate::named_target(target.canonical()), Some(target));
        assert_eq!(
            target.architecture,
            target.selection.target().architecture(),
            "{}",
            target.canonical()
        );
        assert_eq!(
            target.selection.target().object_target(),
            target.selection.backend().contract().artifact_inspection,
            "{}",
            target.canonical()
        );
        assert!(matches!(
            (
                target.architecture,
                target.selection.target().object_target().machine()
            ),
            (
                scoop_lir::TargetArchitecture::Aarch64,
                scoop_lir::ObjectMachineV1::Aarch64
            ) | (
                scoop_lir::TargetArchitecture::X86_64,
                scoop_lir::ObjectMachineV1::X86_64
            ) | (
                scoop_lir::TargetArchitecture::Armv7,
                scoop_lir::ObjectMachineV1::Arm
            ) | (
                scoop_lir::TargetArchitecture::Wasm32,
                scoop_lir::ObjectMachineV1::Wasm32
            )
        ));
        let exception_model = target.selection.target().exception_model();
        let unwind_image = target.selection.target().object_target().unwind_image();
        assert!(unwind_image.supports_exception_model(exception_model));
        assert!(
            target
                .selection
                .backend()
                .contract()
                .unwind_provider
                .supports_exception_model(exception_model)
        );
        assert!(matches!(
            (target.os, target.deployment, target.final_link),
            (
                crate::TargetOs::Darwin,
                crate::DeploymentProfile::Apple(crate::ApplePlatform::MacOs),
                crate::FinalLinkProfile::Darwin
            ) | (
                crate::TargetOs::Ios,
                crate::DeploymentProfile::Apple(
                    crate::ApplePlatform::Ios | crate::ApplePlatform::IosSimulator
                ),
                crate::FinalLinkProfile::Darwin
            ) | (
                crate::TargetOs::Linux,
                crate::DeploymentProfile::Linux,
                crate::FinalLinkProfile::Linux
            ) | (
                crate::TargetOs::Hmos,
                crate::DeploymentProfile::Hmos,
                crate::FinalLinkProfile::Hmos
            ) | (
                crate::TargetOs::Android,
                crate::DeploymentProfile::Android,
                crate::FinalLinkProfile::Android
            ) | (
                crate::TargetOs::Windows,
                crate::DeploymentProfile::Windows,
                crate::FinalLinkProfile::Windows
            ) | (
                crate::TargetOs::Wasi,
                crate::DeploymentProfile::Wasi,
                crate::FinalLinkProfile::Wasi
            )
        ));
        let expected_debug_information = match target.os {
            crate::TargetOs::Darwin
            | crate::TargetOs::Ios
            | crate::TargetOs::Linux
            | crate::TargetOs::Wasi
            | crate::TargetOs::Android
            | crate::TargetOs::Hmos => scoop_lir::BackendDebugInformationFormatV1::Dwarf5,
            crate::TargetOs::Windows => scoop_lir::BackendDebugInformationFormatV1::CodeView,
        };
        assert_eq!(
            target.selection.backend().contract().debug_information,
            expected_debug_information,
            "{}",
            target.canonical()
        );
        for alias in target.aliases {
            assert_eq!(crate::named_target(alias), Some(target));
        }
    }
    for alias in ["arm64-apple-darwin25.6.0", "aarch64-apple-macosx14.0.0"] {
        assert_eq!(
            crate::named_target(alias).unwrap().selection,
            crate::DARWIN_AARCH64_LLVM_23_1
        );
    }
    for invalid in [
        "arm64-apple-darwin25.invalid",
        "arm64-apple-ios-macabi",
        "x86_64-pc-windows-msvc",
        "x86_64-w64-windows-gnu",
    ] {
        assert!(crate::named_target(invalid).is_none());
    }
    let windows = crate::host("windows", "x86_64", "").unwrap();
    assert_eq!(windows.rust_target, "x86_64-pc-windows-gnullvm");
    assert_eq!(
        windows.default_target,
        crate::WINDOWS_X86_64_MSVC_UCRT
            .contract()
            .canonical_triple()
    );
    assert_eq!(
        crate::host("linux", "x86_64", "musl")
            .unwrap()
            .default_target,
        crate::LINUX_X86_64_MUSL.contract().canonical_triple()
    );
    let arm_linux = crate::host("linux", "aarch64", "").unwrap();
    let gnu = crate::LINUX_AARCH64_GNU.contract().canonical_triple();
    let musl = crate::LINUX_AARCH64_MUSL.contract().canonical_triple();
    assert_eq!(arm_linux.default_target, gnu);
    let hmos = crate::HMOS_AARCH64.contract().canonical_triple();
    let android = crate::ANDROID_AARCH64.contract().canonical_triple();
    assert_eq!(arm_linux.distribution_targets, &[gnu, musl, hmos, android]);
    for host in crate::HOSTS {
        assert!(host.distribution_targets.contains(&hmos));
        assert!(host.distribution_targets.contains(&android));
    }
    assert_eq!(
        crate::named_target("aarch64-linux-musl")
            .unwrap()
            .selection
            .target(),
        crate::LINUX_AARCH64_MUSL,
    );
    for alias in ["x86_64-apple-darwin27.0.1", "x86_64-apple-macosx27.0.1"] {
        assert_eq!(
            crate::named_target(alias).unwrap().selection,
            crate::DARWIN_X86_64_LLVM_23_1
        );
    }
    assert_eq!(
        crate::host("macos", "x86_64", "").unwrap().default_target,
        "x86_64-apple-darwin"
    );
    assert_eq!(
        crate::host("macos", "aarch64", "").unwrap().default_target,
        "aarch64-apple-darwin"
    );

    let darwin = crate::named_target("aarch64-apple-darwin").unwrap();
    assert_eq!(darwin.os, crate::TargetOs::Darwin);
    assert_eq!(darwin.source_os(), "darwin");
    assert_eq!(darwin.architecture, scoop_lir::TargetArchitecture::Aarch64);
    assert_eq!(darwin.source_arch(), "aarch64");

    let linux = crate::named_target("x86_64-unknown-linux-gnu").unwrap();
    assert_eq!(linux.os, crate::TargetOs::Linux);
    assert_eq!(linux.source_os(), "linux");
    assert_eq!(linux.architecture, scoop_lir::TargetArchitecture::X86_64);
    assert_eq!(linux.source_arch(), "x86_64");

    let windows = crate::named_target("x86_64-pc-windows-msvc-ucrt").unwrap();
    assert_eq!(windows.os, crate::TargetOs::Windows);
    assert_eq!(windows.source_os(), "windows");
    assert_eq!(windows.architecture, scoop_lir::TargetArchitecture::X86_64);
    assert_eq!(windows.source_arch(), "x86_64");
}

#[test]
fn windows_environments_keep_distinct_identity_and_seh_frame_recovery() {
    let profiles = [
        crate::WINDOWS_X86_64_MSVC_UCRT,
        crate::WINDOWS_X86_64_MINGW_MSVCRT,
        crate::WINDOWS_X86_64_MINGW_UCRT,
    ];
    let fingerprints = profiles.map(|profile| profile.fingerprint().unwrap().to_string());
    assert_eq!(
        fingerprints
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        3
    );
    for profile in profiles {
        let selection = crate::selection(profile.id()).unwrap();
        assert_eq!(selection.backend(), crate::LLVM_23_1_WINDOWS_X86_64);
        assert_eq!(
            profile.native_object_format(),
            scoop_lir::NativeObjectFormat::Coff64
        );
        assert_eq!(
            profile.contract().native_symbol_normalization(),
            NativeSymbolNormalization::CoffIdentity
        );
        assert_eq!(
            profile.contract().scoop_abi_classifier(),
            scoop_lir::ScoopAbiClassifier::Win64AggregatePartsAndIndirectInterfaceResult
        );
        assert_eq!(
            profile.object_target().unwind_image(),
            scoop_lir::ObjectUnwindImageV1::CoffAmd64PdataXdata
        );
        assert!(matches!(
            selection
                .backend()
                .contract()
                .stack_roots
                .machine_frame()
                .unwrap(),
            scoop_lir::MachineFrameRecoveryV1::WindowsAmd64VirtualUnwind
        ));
        assert_eq!(
            scoop_lir::TargetEhSupportV1::ScoopPersonality.logical_symbol_for_target(profile),
            "scoop_eh_personality_seh"
        );
    }
}

#[test]
fn linux_libcs_have_distinct_targets_and_share_each_machines_backend() {
    for (gnu, musl) in [
        (crate::LINUX_X86_64_GNU_ID, crate::LINUX_X86_64_MUSL_ID),
        (crate::LINUX_AARCH64_GNU_ID, crate::LINUX_AARCH64_MUSL_ID),
    ] {
        let gnu = crate::selection(gnu).unwrap();
        let musl = crate::selection(musl).unwrap();
        assert_eq!(gnu.backend(), musl.backend());
        assert_ne!(
            gnu.backend().wire_id(),
            crate::LLVM_23_1_DARWIN_AARCH64.wire_id()
        );
        assert_ne!(
            gnu.backend().fingerprint().unwrap(),
            crate::LLVM_23_1_DARWIN_AARCH64.fingerprint().unwrap()
        );
        assert_ne!(gnu.target().wire_id(), musl.target().wire_id());
        assert_ne!(
            gnu.target().fingerprint().unwrap(),
            musl.target().fingerprint().unwrap()
        );
        for profile in [gnu.target(), musl.target()] {
            assert_eq!(
                profile.object_target().unwind_image(),
                scoop_lir::ObjectUnwindImageV1::ElfEhFrame
            );
            assert_eq!(
                profile.contract().native_symbol_normalization(),
                NativeSymbolNormalization::ElfIdentity
            );
            assert_eq!(profile.contract().stack_alignment_bytes(), 16);
            assert_eq!(profile.managed_pointer_layout().size_bytes(), 8);
            assert_eq!(
                profile.native_object_format().wire_id(),
                scoop_identity::ObjectFormatId::elf_relocatable()
            );
            assert_eq!(
                profile
                    .contract()
                    .native_symbol_normalization()
                    .compiler_generated_object_symbol("_entry"),
                "_entry"
            );
        }
    }
}

#[test]
fn ilp32_keeps_execution_abi_and_object_format_independent() {
    use scoop_lir::{NativeObjectFormat as Format, ProcedureAbi as Abi, StackRoots};
    for (profile, os, abi, format, stack) in [
        (
            crate::LINUX_ARMV7_GNU,
            "linux",
            Abi::Aapcs32Vfp,
            Format::Elf32,
            8,
        ),
        (
            crate::LINUX_ARMV7_MUSL,
            "linux",
            Abi::Aapcs32Vfp,
            Format::Elf32,
            8,
        ),
        (
            crate::WASM32_WASIP1,
            "wasi",
            Abi::WasmBasic,
            Format::Wasm,
            16,
        ),
        (
            crate::WASM32_WASIP2,
            "wasi",
            Abi::WasmBasic,
            Format::Wasm,
            16,
        ),
        (
            crate::WASM32_WASIP3,
            "wasi",
            Abi::WasmBasic,
            Format::Wasm,
            16,
        ),
    ] {
        let target = crate::definition(profile.id()).unwrap();
        assert_eq!(target.source_os(), os);
        assert_eq!(target.data_model, crate::DataModel::Ilp32);
        assert_eq!(profile.procedure_abi(), abi);
        assert_eq!(profile.native_object_format(), format);
        assert_eq!(profile.description().stack_alignment, stack);
        assert_eq!(profile.array_length_layout().size_bytes(), 8);
        for pointer in [
            profile.data_pointer().layout(),
            profile.code_pointer().layout(),
            profile.metadata_pointer_layout(),
            profile.managed_pointer_layout(),
        ] {
            assert_eq!(pointer, scoop_lir::ScalarLayout::new(4, 4));
        }
        let backend = target.selection.backend().contract();
        assert_eq!(backend.stack_roots, StackRoots::ExplicitFrames);
        assert!(backend.lsda.is_none());
        assert!(crate::wasm_gc_target(profile.id()).is_none());
    }
    assert_eq!(
        crate::LINUX_AARCH64_GNU
            .data_pointer()
            .layout()
            .size_bytes(),
        8
    );
    assert_ne!(
        crate::compilation_target("wasm32-wasip1"),
        crate::compilation_target(crate::WASM32_GC.canonical)
    );
}
