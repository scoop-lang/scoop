use std::collections::BTreeMap;
use std::sync::Arc;

use inkwell::context::Context;
use inkwell::memory_buffer::MemoryBuffer;
use inkwell::module::Module;
use scoop_lir::{CallerRootSource, GcEffect};

use super::{ExpectedRoot, ExpectedSafepoints, ExpectedSite, ExpectedStatepoint};
use crate::ValidatedBackendProfile;

#[path = "statepoint_tests/address_bits.rs"]
mod address_bits;

#[path = "statepoint_tests/aggregate_loads.rs"]
mod aggregate_loads;
#[path = "statepoint_tests/aggregate_merge_roots.rs"]
mod aggregate_merge_roots;
#[path = "statepoint_tests/aggregate_uses.rs"]
mod aggregate_uses;
#[path = "statepoint_tests/atomic_refs.rs"]
mod atomic_refs;
#[path = "statepoint_tests/bounded_loops.rs"]
mod bounded_loops;
#[path = "statepoint_tests/branch_loads.rs"]
mod branch_loads;
#[path = "statepoint_tests/call_frame.rs"]
mod call_frame;
#[path = "statepoint_tests/constant_roots.rs"]
mod constant_roots;
#[path = "statepoint_tests/copied_aggregate.rs"]
mod copied_aggregate;
#[path = "statepoint_tests/copies.rs"]
mod copies;
#[path = "statepoint_tests/dead_arguments.rs"]
mod dead_arguments;
#[path = "statepoint_tests/guarded_unwrap.rs"]
mod guarded_unwrap;
#[path = "statepoint_tests/interface_parts.rs"]
mod interface_parts;
#[path = "statepoint_tests/late_branches.rs"]
mod late_branches;
#[path = "statepoint_tests/late_comparisons.rs"]
mod late_comparisons;
#[path = "statepoint_tests/loops.rs"]
mod loops;
#[path = "statepoint_tests/manifest.rs"]
mod manifest_selection;
#[path = "statepoint_tests/nogc_loops.rs"]
mod nogc_loops;
#[path = "statepoint_tests/nonduplicable.rs"]
mod nonduplicable;
#[path = "statepoint_tests/null_paths.rs"]
mod null_paths;
#[path = "statepoint_tests/optimized.rs"]
mod optimized;
#[path = "statepoint_tests/ranges.rs"]
mod ranges;
#[path = "statepoint_tests/root_storage.rs"]
mod root_storage;
#[path = "statepoint_tests/terminal_arguments.rs"]
mod terminal_arguments;
#[path = "statepoint_tests/terminal_poll.rs"]
mod terminal_poll;

#[path = "statepoint_tests/tail_duplication.rs"]
mod tail_duplication;

fn parse<'ctx>(context: &'ctx Context, ir: &str) -> Module<'ctx> {
    let buffer = MemoryBuffer::create_from_memory_range_copy(ir.as_bytes(), "statepoint-test");
    let module = context
        .create_module_from_ir(buffer)
        .expect("test LLVM IR parses");
    module.verify().expect("test LLVM IR verifies");
    module
}

fn manifest(site: Option<(u64, ExpectedStatepoint)>) -> ExpectedSafepoints {
    ExpectedSafepoints {
        sites: site
            .map(|(id, statepoint)| {
                (
                    id,
                    ExpectedSite {
                        function: "f".to_string(),
                        block: "entry".to_string(),
                        statepoint,
                    },
                )
            })
            .into_iter()
            .collect(),
        functions: BTreeMap::from([("f".to_string(), GcEffect::Managed)]).into(),
    }
}

fn one_root() -> ExpectedStatepoint {
    ExpectedStatepoint::Relocating(
        vec![ExpectedRoot {
            source: CallerRootSource::Param(0),
            byte_offset: 0,
        }]
        .into(),
    )
}

fn assert_machine_site_count(path: &std::path::Path, expected: usize) {
    use object::{Object, ObjectSection};
    let bytes = std::fs::read(path).unwrap();
    let object = object::File::parse(bytes.as_slice()).unwrap();
    let section = object
        .section_by_name("__llvm_stackmaps")
        .or_else(|| object.section_by_name(".llvm_stackmaps"))
        .unwrap();
    let data = section.data().unwrap();
    assert_eq!(data[0], 3);
    assert_eq!(
        u32::from_le_bytes(data[12..16].try_into().unwrap()) as usize,
        expected
    );
}

fn assert_machine_root_counts(
    path: &std::path::Path,
    expected: &crate::statepoint::LoweredSafepoints,
) {
    use object::{Object, ObjectSection};
    let bytes = std::fs::read(path).unwrap();
    let object = object::File::parse(bytes.as_slice()).unwrap();
    let section = object
        .section_by_name("__llvm_stackmaps")
        .or_else(|| object.section_by_name(".llvm_stackmaps"))
        .unwrap();
    let parsed = scoop_slib::parse_llvm_stackmap_section_v3(section.data().unwrap()).unwrap();
    let actual = parsed
        .functions()
        .iter()
        .flat_map(|function| function.records())
        .map(|record| {
            // A one-word explicit GC slot replaces one base/derived pair.
            let locations = record.locations();
            let direct_slots = locations[3..]
                .iter()
                .rev()
                .take_while(|slot| slot.kind() == 2)
                .count();
            (record.safepoint_id(), locations.len() + direct_slots)
        })
        .collect::<BTreeMap<_, _>>();
    assert_eq!(parsed.record_count(), actual.len());
    let expected = expected
        .roots
        .keys()
        .map(|id| (*id, 3 + 2 * expected.root_count(*id).unwrap()))
        .collect::<BTreeMap<_, _>>();
    assert_eq!(actual, expected);
}

#[test]
fn explicit_frames_publish_only_object_bases_and_restore_interior_addresses() {
    // No machine backend is needed to exercise the post-RS4GC pass.
    for profile in [
        scoop_target_data::LINUX_ARMV7_GNU_LLVM_23_1,
        scoop_target_data::LINUX_ARMV7_MUSL_LLVM_23_1,
        scoop_target_data::WASM32_WASIP1_LLVM_23_1,
        scoop_target_data::WASM32_WASIP2_LLVM_23_1,
        scoop_target_data::WASM32_WASIP3_LLVM_23_1,
    ] {
        let profile = ValidatedBackendProfile::for_selection(profile).unwrap();
        let context = Context::create();
        let module = parse(
            &context,
            r#"
target datalayout = "e-p:32:32-i64:64"
declare void @collect()
declare token @llvm.experimental.gc.statepoint.p0(i64, i32, ptr, i32, i32, ...)
declare ptr addrspace(1) @llvm.experimental.gc.relocate.p1(token, i32, i32)
define i8 @read(ptr addrspace(1) %root, i32 %offset) gc "statepoint-example" {
  %field = getelementptr i8, ptr addrspace(1) %root, i32 %offset
  %s = call token (i64, i32, ptr, i32, i32, ...) @llvm.experimental.gc.statepoint.p0(i64 1, i32 0, ptr elementtype(void ()) @collect, i32 0, i32 0, i32 0, i32 0) ["gc-live"(ptr addrspace(1) %root, ptr addrspace(1) %field)]
  %r = call ptr addrspace(1) @llvm.experimental.gc.relocate.p1(token %s, i32 0, i32 1)
  %result = load i8, ptr addrspace(1) %r
  ret i8 %result
}
"#,
        );
        super::lowered::explicit_frames(&module, profile).unwrap();
        let ir = module.print_to_string().to_string();
        assert!(
            ir.lines().any(
                |line| line.contains("call void @scoop_rt_push_caller_roots(")
                    && line.contains("ptr null, i64 1)")
            ),
            "{ir}"
        );
        let after = ir.split_once("call void @collect()").unwrap().1;
        assert!(
            after.contains("getelementptr i8")
                && after.contains("call void @scoop_rt_pop_caller_roots"),
            "{ir}"
        );
        assert!(!ir.contains("call token"), "{ir}");
    }
}
