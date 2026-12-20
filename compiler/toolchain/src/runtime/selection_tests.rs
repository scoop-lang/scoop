use std::collections::BTreeSet;

use scoop_lir::LirTargetProfile;

use super::ValidatedRuntimeBuildProfile;

struct ExpectedComponents {
    bundle: &'static str,
    os: &'static str,
    image: &'static str,
    loaded_image: Option<&'static str>,
    trace_loader: Option<&'static str>,
    arch: &'static str,
    frame: &'static str,
    managed_entry: &'static str,

    metadata_image_ops: &'static str,
    thread_vm_ops: &'static str,
    managed_frame_ops: &'static str,
    c_long_size: &'static str,
    image_machine: Option<&'static str>,
    inline_gc_forwarding: bool,
    no_red_zone: bool,
}

fn assert_components(target: LirTargetProfile, expected: ExpectedComponents) {
    let profile = ValidatedRuntimeBuildProfile::for_target(target).unwrap();
    let sources = profile.runtime_sources(false);
    let unique_sources: BTreeSet<_> = sources.iter().copied().collect();
    assert_eq!(unique_sources.len(), sources.len());
    for expected_source in [
        expected.bundle,
        expected.os,
        expected.image,
        expected.arch,
        expected.frame,
        expected.managed_entry,
    ] {
        assert!(
            unique_sources.contains(expected_source),
            "{} does not select {expected_source}",
            profile.canonical_triple()
        );
    }
    assert!(
        expected
            .trace_loader
            .map(|source| unique_sources.contains(source))
            .unwrap_or_else(|| { !unique_sources.contains("runtime/src/stack_trace/linux.c") }),
        "{} selects the wrong trace loader",
        profile.canonical_triple()
    );
    assert!(
        expected
            .loaded_image
            .map(|source| unique_sources.contains(source))
            .unwrap_or_else(|| {
                !unique_sources.contains("runtime/src/platform/loader/linux_elf.c")
            }),
        "{} selects the wrong loaded-image provider",
        profile.canonical_triple()
    );
    let flags = profile.runtime_c_flags();
    let has_flag = |expected| flags.iter().any(|flag| flag == expected);
    assert_eq!(has_flag("-mno-red-zone"), expected.no_red_zone);
    for expected_flag in [
        expected.metadata_image_ops,
        expected.thread_vm_ops,
        expected.managed_frame_ops,
        expected.c_long_size,
    ] {
        assert!(
            has_flag(expected_flag),
            "{} does not select {expected_flag}",
            profile.canonical_triple()
        );
    }
    assert_eq!(
        has_flag("-DSCOOP_PLATFORM_INLINE_GC_FORWARDING=1"),
        expected.inline_gc_forwarding
    );
    assert_eq!(
        has_flag("-DSCOOP_PLATFORM_INLINE_GC_FORWARDING=0"),
        !expected.inline_gc_forwarding
    );
    assert_eq!(
        flags
            .iter()
            .map(String::as_str)
            .find(|flag| flag.starts_with("-DSCOOP_PE_IMAGE_MACHINE=")),
        expected.image_machine
    );
}

#[test]
fn runtime_selects_the_float_guard_for_the_target_abi() {
    use scoop_target_data::*;
    let arm = Some("-DSCOOP_DARWIN_AARCH64_FLOAT=1");
    let x86 = Some("-DSCOOP_X86_64_FLOAT=1");
    for (target, expected) in [
        (DARWIN_AARCH64, arm),
        (IOS_AARCH64, arm),
        (IOS_SIMULATOR_AARCH64, arm),
        (DARWIN_X86_64, x86),
        (LINUX_X86_64_GNU, x86),
        (LINUX_X86_64_MUSL, x86),
        (WINDOWS_X86_64_MSVC_UCRT, x86),
        (WINDOWS_X86_64_MINGW_MSVCRT, x86),
        (WINDOWS_X86_64_MINGW_UCRT, x86),
        (LINUX_AARCH64_GNU, None),
        (LINUX_AARCH64_MUSL, None),
        (HMOS_AARCH64, None),
    ] {
        let profile = ValidatedRuntimeBuildProfile::for_target(target).unwrap();
        assert_eq!(
            profile
                .runtime_c_flags()
                .iter()
                .map(String::as_str)
                .find(|flag| flag.ends_with("_FLOAT=1")),
            expected,
            "{}",
            profile.canonical_triple()
        );
    }
}

#[test]
fn current_targets_compose_runtime_from_independent_facts() {
    assert_components(
        scoop_target_data::DARWIN_AARCH64,
        ExpectedComponents {
            bundle: "runtime/src/platform/bundle.c",
            os: "runtime/src/platform/os/darwin.c",
            image: "runtime/src/platform/image/macho.c",
            loaded_image: None,
            trace_loader: None,
            arch: "runtime/src/platform/arch/aarch64_float_environment.c",
            frame: "runtime/src/platform/frame/darwin_aarch64.c",
            managed_entry: "runtime/src/platform/frame/darwin_aarch64_macho.S",

            metadata_image_ops: "-DSCOOP_PLATFORM_METADATA_IMAGE_OPS=scoop_macho_metadata_image_ops",
            thread_vm_ops: "-DSCOOP_PLATFORM_THREAD_VM_OPS=scoop_darwin_thread_vm_ops",
            managed_frame_ops: "-DSCOOP_PLATFORM_MANAGED_FRAME_OPS=scoop_darwin_aarch64_managed_frame_ops",
            c_long_size: "-DSCOOP_TARGET_LONG_SIZE=8",
            image_machine: None,
            inline_gc_forwarding: false,
            no_red_zone: false,
        },
    );
    assert_components(
        scoop_target_data::DARWIN_X86_64,
        ExpectedComponents {
            bundle: "runtime/src/platform/bundle.c",
            os: "runtime/src/platform/os/darwin.c",
            image: "runtime/src/platform/image/macho.c",
            loaded_image: None,
            trace_loader: None,
            arch: "runtime/src/platform/arch/x86_64_float_environment.c",
            frame: "runtime/src/platform/frame/sysv_amd64.c",
            managed_entry: "runtime/src/platform/frame/sysv_amd64_macho.S",

            metadata_image_ops: "-DSCOOP_PLATFORM_METADATA_IMAGE_OPS=scoop_macho_metadata_image_ops",
            thread_vm_ops: "-DSCOOP_PLATFORM_THREAD_VM_OPS=scoop_darwin_thread_vm_ops",
            managed_frame_ops: "-DSCOOP_PLATFORM_MANAGED_FRAME_OPS=scoop_sysv_amd64_managed_frame_ops",
            c_long_size: "-DSCOOP_TARGET_LONG_SIZE=8",
            image_machine: None,
            inline_gc_forwarding: true,
            no_red_zone: true,
        },
    );
    for target in [
        scoop_target_data::LINUX_X86_64_GNU,
        scoop_target_data::LINUX_X86_64_MUSL,
    ] {
        assert_components(
            target,
            ExpectedComponents {
                bundle: "runtime/src/platform/bundle.c",
                os: "runtime/src/platform/os/linux.c",
                image: "runtime/src/platform/image/elf.c",
                loaded_image: Some("runtime/src/platform/loader/linux_elf.c"),
                trace_loader: Some("runtime/src/stack_trace/linux.c"),
                arch: "runtime/src/platform/arch/x86_64_float_environment.c",
                frame: "runtime/src/platform/frame/sysv_amd64.c",
                managed_entry: "runtime/src/platform/frame/sysv_amd64_elf.S",

                metadata_image_ops: "-DSCOOP_PLATFORM_METADATA_IMAGE_OPS=scoop_linux_elf_metadata_image_ops",
                thread_vm_ops: "-DSCOOP_PLATFORM_THREAD_VM_OPS=scoop_linux_thread_vm_ops",
                managed_frame_ops: "-DSCOOP_PLATFORM_MANAGED_FRAME_OPS=scoop_sysv_amd64_managed_frame_ops",
                c_long_size: "-DSCOOP_TARGET_LONG_SIZE=8",
                image_machine: None,
                inline_gc_forwarding: true,
                no_red_zone: true,
            },
        );
    }
    for target in [
        scoop_target_data::WINDOWS_X86_64_MSVC_UCRT,
        scoop_target_data::WINDOWS_X86_64_MINGW_MSVCRT,
        scoop_target_data::WINDOWS_X86_64_MINGW_UCRT,
    ] {
        assert_components(
            target,
            ExpectedComponents {
                bundle: "runtime/src/platform/bundle.c",
                os: "runtime/src/platform/os/windows.c",
                image: "runtime/src/platform/image/pe.c",
                loaded_image: None,
                trace_loader: None,
                arch: "runtime/src/platform/arch/x86_64_float_environment.c",
                frame: "runtime/src/platform/frame/windows_amd64_virtual_unwind.c",
                managed_entry: "runtime/src/platform/frame/windows_amd64_coff_managed_entry.S",

                metadata_image_ops: "-DSCOOP_PLATFORM_METADATA_IMAGE_OPS=scoop_pe_metadata_image_ops",
                thread_vm_ops: "-DSCOOP_PLATFORM_THREAD_VM_OPS=scoop_windows_thread_vm_ops",
                managed_frame_ops: "-DSCOOP_PLATFORM_MANAGED_FRAME_OPS=scoop_windows_amd64_managed_frame_ops",
                c_long_size: "-DSCOOP_TARGET_LONG_SIZE=4",
                image_machine: Some("-DSCOOP_PE_IMAGE_MACHINE=IMAGE_FILE_MACHINE_AMD64"),
                inline_gc_forwarding: true,
                no_red_zone: true,
            },
        );
    }
}

#[test]
fn libc_environment_does_not_change_runtime_component_selection() {
    let linux_gnu =
        ValidatedRuntimeBuildProfile::for_target(scoop_target_data::LINUX_X86_64_GNU).unwrap();
    let linux_musl =
        ValidatedRuntimeBuildProfile::for_target(scoop_target_data::LINUX_X86_64_MUSL).unwrap();
    assert_eq!(
        linux_gnu.runtime_sources(false),
        linux_musl.runtime_sources(false)
    );
    assert_eq!(linux_gnu.runtime_c_flags(), linux_musl.runtime_c_flags());

    let windows_targets = [
        scoop_target_data::WINDOWS_X86_64_MSVC_UCRT,
        scoop_target_data::WINDOWS_X86_64_MINGW_MSVCRT,
        scoop_target_data::WINDOWS_X86_64_MINGW_UCRT,
    ];
    let baseline = ValidatedRuntimeBuildProfile::for_target(windows_targets[0]).unwrap();
    for target in windows_targets.into_iter().skip(1) {
        let candidate = ValidatedRuntimeBuildProfile::for_target(target).unwrap();
        assert_eq!(
            baseline.runtime_sources(false),
            candidate.runtime_sources(false)
        );
        assert_eq!(baseline.runtime_c_flags(), candidate.runtime_c_flags());
    }
}

#[test]
fn explicit_roots_do_not_link_stack_walkers_or_native_unwinders() {
    for (target, image, os) in [
        (scoop_target_data::LINUX_ARMV7_GNU, "elf", "linux"),
        (scoop_target_data::WASM32_WASIP1, "static", "wasi"),
    ] {
        let profile = ValidatedRuntimeBuildProfile::for_target(target).unwrap();
        let files = profile.runtime_sources(false);
        assert_eq!(files.len(), files.iter().collect::<BTreeSet<_>>().len());
        for name in [
            "gc/collector",
            "gc/evacuation",
            "platform/frame/explicit",
            "stack_trace/disabled",
            &format!("platform/image/{image}"),
            &format!("platform/os/{os}"),
        ] {
            assert!(
                files.contains(&format!("runtime/src/{name}.c").as_str()),
                "{name}"
            );
        }
        assert!(!files.iter().any(|file| file.contains("stackmap")
            || file.contains("stack_roots")
            || file.contains("libbacktrace")
            || file.contains("lsda")
            || file.ends_with(".S")));
        let flags = profile.runtime_c_flags();
        for flag in [
            "SCOOP_TARGET_LONG_SIZE=4",
            "SCOOP_TARGET_POINTER_SIZE=4",
            "SCOOP_EXPLICIT_FRAMES=1",
            "SCOOP_EXPLICIT_EH=1",
        ] {
            assert!(flags.contains(&format!("-D{flag}")), "{flag}");
        }
    }
}
