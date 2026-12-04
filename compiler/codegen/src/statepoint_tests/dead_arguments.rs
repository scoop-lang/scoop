use super::*;
use inkwell::targets::FileType;
use scoop_lir::OptimizationMode;

#[test]
fn returning_call_keeps_argument_root_through_target_memcmp_expansion() {
    for target in [
        scoop_target_data::DARWIN_AARCH64_ID,
        scoop_target_data::LINUX_AARCH64_GNU_ID,
        scoop_target_data::DARWIN_X86_64_ID,
        scoop_target_data::LINUX_X86_64_GNU_ID,
        scoop_target_data::LINUX_X86_64_MUSL_ID,
        scoop_target_data::WINDOWS_X86_64_MSVC_UCRT_ID,
    ] {
        for mode in [OptimizationMode::Debug, OptimizationMode::Release] {
            let profile = ValidatedBackendProfile::for_selection(
                scoop_target_data::selection(target).unwrap(),
            )
            .unwrap()
            .with_optimization(mode);
            let machine = profile.create_target_machine().unwrap();
            let context = Context::create();
            let llvm = parse(
                &context,
                r#"
declare i32 @memcmp(ptr, ptr, i64) #1
declare void @consume(ptr addrspace(1), ptr)
define i1 @f(ptr addrspace(1) %object, ptr %itab, ptr %other) gc "statepoint-example" {
entry:
  %comparison = call i32 @memcmp(ptr %itab, ptr %other, i64 16) #1
  %equal = icmp eq i32 %comparison, 0
  call void @consume(ptr addrspace(1) %object, ptr %itab) #0
  ret i1 %equal
}

attributes #0 = { noduplicate "statepoint-id"="7" }
attributes #1 = { "gc-leaf-function" }
"#,
            );
            llvm.set_triple(&machine.get_triple());
            llvm.set_data_layout(&machine.get_target_data().get_data_layout());
            let expected = manifest(Some((7, ExpectedStatepoint::Relocating(Vec::new().into()))));
            let plan = crate::statepoint::rewrite(&llvm, &machine, &expected, profile).unwrap();
            llvm.verify().unwrap();
            let ir = llvm.print_to_string().to_string();
            let uses_slot = matches!(
                target,
                scoop_target_data::DARWIN_AARCH64_ID | scoop_target_data::LINUX_AARCH64_GNU_ID
            );
            assert_eq!(
                ir.contains("\"gc-live\"(ptr %call.root)"),
                uses_slot,
                "{ir}"
            );
            let has_relocation = ir.lines().any(|line| {
                line.contains(" call ") && line.contains("@llvm.experimental.gc.relocate")
            });
            assert_eq!(has_relocation, !uses_slot, "{ir}");
            assert_eq!(plan.root_count(7), Some(1));
            let directory = tempfile::tempdir().unwrap();
            let object = directory.path().join("dead-argument.o");
            machine
                .write_to_file(&llvm, FileType::Object, &object)
                .unwrap();
            assert_machine_root_counts(&object, &plan);
        }
    }
}

#[test]
fn duplicate_argument_and_continuation_loads_share_one_physical_root() {
    for target in [
        scoop_target_data::DARWIN_AARCH64_ID,
        scoop_target_data::LINUX_X86_64_GNU_ID,
        scoop_target_data::LINUX_X86_64_MUSL_ID,
    ] {
        for mode in [OptimizationMode::Debug, OptimizationMode::Release] {
            let profile = ValidatedBackendProfile::for_selection(
                scoop_target_data::selection(target).unwrap(),
            )
            .unwrap()
            .with_optimization(mode);
            let machine = profile.create_target_machine().unwrap();
            let context = Context::create();
            let llvm = parse(
                &context,
                r#"
declare void @consume(ptr addrspace(1))
declare void @llvm.fake.use(...)
define void @f(ptr %storage) gc "statepoint-example" {
entry:
  %argument = load ptr addrspace(1), ptr %storage
  %continuation = load ptr addrspace(1), ptr %storage
  call void @consume(ptr addrspace(1) %argument) #0
  call void (...) @llvm.fake.use(ptr addrspace(1) %continuation) #1, !scoop.statepoint-root-identity !0
  store volatile ptr addrspace(1) %continuation, ptr %storage
  ret void
}
attributes #0 = { noduplicate "statepoint-id"="7" }
attributes #1 = { noduplicate }
!0 = !{i64 7, i64 0, i64 0, i64 0}
"#,
            );
            llvm.set_triple(&machine.get_triple());
            llvm.set_data_layout(&machine.get_target_data().get_data_layout());
            let plan = crate::statepoint::rewrite(
                &llvm,
                &machine,
                &manifest(Some((7, one_root()))),
                profile,
            )
            .unwrap();
            assert_eq!(plan.root_count(7), Some(1));
            let directory = tempfile::tempdir().unwrap();
            let object = directory.path().join("shared-argument.o");
            machine
                .write_to_file(&llvm, FileType::Object, &object)
                .unwrap();
            assert_machine_root_counts(&object, &plan);
        }
    }
}

#[test]
fn mixed_calls_keep_each_distinct_root_and_reuse_explicit_slots() {
    for target in [
        scoop_target_data::DARWIN_AARCH64_ID,
        scoop_target_data::LINUX_AARCH64_GNU_ID,
        scoop_target_data::LINUX_X86_64_GNU_ID,
    ] {
        let profile =
            ValidatedBackendProfile::for_selection(scoop_target_data::selection(target).unwrap())
                .unwrap()
                .with_optimization(OptimizationMode::Release);
        let machine = profile.create_target_machine().unwrap();
        let context = Context::create();
        let llvm = parse(
            &context,
            r#"
declare ptr addrspace(1) @consume(ptr addrspace(1), ptr addrspace(1))
define ptr addrspace(1) @f(ptr addrspace(1) %keep, ptr addrspace(1) %a,
                           ptr addrspace(1) %b) gc "statepoint-example" {
entry:
  %next = call ptr addrspace(1) @consume(ptr addrspace(1) %a, ptr addrspace(1) %b) #0
  call ptr addrspace(1) @consume(ptr addrspace(1) %next, ptr addrspace(1) %next) #1
  ret ptr addrspace(1) %keep
}
attributes #0 = { noduplicate "statepoint-id"="7" }
attributes #1 = { noduplicate "statepoint-id"="8" }
"#,
        );
        llvm.set_triple(&machine.get_triple());
        llvm.set_data_layout(&machine.get_target_data().get_data_layout());
        let mut expected = manifest(Some((7, ExpectedStatepoint::Relocating(Vec::new().into()))));
        expected.sites.insert(8, expected.sites[&7].clone());
        let plan = crate::statepoint::rewrite(&llvm, &machine, &expected, profile).unwrap();
        llvm.verify().unwrap();
        let ir = llvm.print_to_string().to_string();
        let (slots, expected_relocations) = if target == scoop_target_data::LINUX_X86_64_GNU_ID {
            (0, 5)
        } else {
            (2, 2)
        };
        assert_eq!(
            ir.matches(" = alloca ptr addrspace(1)").count(),
            slots,
            "{ir}"
        );
        let relocations = ir
            .lines()
            .filter(|line| {
                line.contains(" call ") && line.contains("@llvm.experimental.gc.relocate")
            })
            .count();
        assert_eq!(relocations, expected_relocations, "{ir}");
        assert_eq!(plan.root_count(7), Some(3));
        assert_eq!(plan.root_count(8), Some(2));
        let directory = tempfile::tempdir().unwrap();
        let object = directory.path().join("mixed-roots.o");
        machine
            .write_to_file(&llvm, FileType::Object, &object)
            .unwrap();
        assert_machine_root_counts(&object, &plan);
    }
}
