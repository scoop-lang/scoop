pub(super) const NATIVE_SERVICES: &[&str] = &[
    "runtime/src/rt.c",
    "runtime/src/receiver_profile.c",
    "runtime/src/io.c",
    "runtime/src/process.c",
    "vendor/ryu/ryu/f2s.c",
    "vendor/ryu/ryu/d2s.c",
    "runtime/src/strings.c",
];
pub(super) const STARTUP: &[&str] = &[
    "runtime/src/startup.c",
    "runtime/src/startup/images.c",
    "runtime/src/startup/failure.c",
    "runtime/src/startup/gateway.c",
];
pub(super) const OBJECTS: &[&str] = &[
    "runtime/src/boxing.c",
    "runtime/src/task_context.c",
    "runtime/src/value_shape.c",
];
pub(super) const EXCEPTIONS: &[&str] = &[
    "runtime/src/eh.c",
    "runtime/src/throwable.c",
    "runtime/src/stack_trace/throwable_report.c",
];
pub(super) const INITIALIZATION: &[&str] = &["runtime/src/initialization.c"];
pub(super) const IMAGES: &[&str] = &[
    "runtime/src/image/ranges.c",
    "runtime/src/image/checks.c",
    "runtime/src/image/dependencies.c",
    "runtime/src/image/records.c",
    "runtime/src/image/registry.c",
    "runtime/src/image/lookup.c",
    "runtime/src/image/active.c",
    "runtime/src/image/scan_ranges.c",
    "runtime/src/image/types.c",
    "runtime/src/image/context_keys.c",
    "runtime/src/image/type_relations.c",
    "runtime/src/image/storage.c",
    "runtime/src/image/immortals.c",
    "runtime/src/image/units.c",
    "runtime/src/image/allocation_ranges.c",
];
pub(super) const GC_ENTRIES: &[&str] = &[
    "runtime/src/gc_binding/entries.c",
    "runtime/src/gc_binding/pressure.c",
];
pub(super) const ALLOCATION: &[&str] = &[
    "runtime/src/gc/pressure.c",
    "runtime/src/gc/capacity.c",
    "runtime/src/gc/allocation.c",
    "runtime/src/gc/mutator.c",
];
pub(super) const MUTATOR_BINDING: &[&str] = &[
    "runtime/src/gc_binding/threads.c",
    "runtime/src/gc_binding/values.c",
];
pub(super) const COLLECTION: &[&str] = &[
    "runtime/src/gc/collector.c",
    "runtime/src/gc/trace.c",
    "runtime/src/gc/mark.c",
    "runtime/src/gc/mark_objects.c",
    "runtime/src/gc/mark_queue.c",
    "runtime/src/gc/mark_workspace.c",
];
pub(super) const SERIAL_EXECUTION: &[&str] = &["runtime/src/gc/mark_serial.c"];
pub(super) const POOL_EXECUTION: &[&str] = &["runtime/src/gc/mark_pool.c"];
pub(super) const UPDATE: &[&str] = &[
    "runtime/src/gc/relocation.c",
    "runtime/src/gc/update.c",
    "runtime/src/gc/time.c",
];
pub(super) const SCANNING: &[&str] = &[
    "runtime/src/gc_binding/collector_roots.c",
    "runtime/src/gc_binding/scan.c",
];
pub(super) const REMEMBERED: &[&str] = &["runtime/src/gc/remembered.c"];
pub(super) const EVACUATION_PLAN: &[&str] = &[
    "runtime/src/gc/evacuation_plan.c",
    "runtime/src/gc/evacuation_copy.c",
    "runtime/src/gc/old_slots.c",
    "runtime/src/gc/evacuation_sources.c",
];
pub(super) const GC_STATISTICS: &[&str] = &["runtime/src/gc/statistics.c"];
pub(super) const RECLAMATION: &[&str] = &[
    "runtime/src/gc/evacuation.c",
    "runtime/src/gc/reclamation.c",
    "runtime/src/gc/block_release.c",
    "runtime/src/gc/block_sweep.c",
    "runtime/src/gc/memory_return.c",
];
pub(super) const HEAP: &[&str] = &[
    "runtime/src/gc/configuration.c",
    "runtime/src/gc/heap.c",
    "runtime/src/gc/regions.c",
    "runtime/src/gc/blocks.c",
    "runtime/src/gc/free_runs.c",
    "runtime/src/gc/page_map.c",
    "runtime/src/gc/cards.c",
    "runtime/src/gc/heap_objects.c",
    "runtime/src/gc/handles.c",
];
pub(super) const ROOTS: &[&str] = &[
    "runtime/src/gc_binding/root_frames.c",
    "runtime/src/gc_binding/roots.c",
];
pub(super) const PTHREAD_ATTACHMENTS: &[&str] = &["runtime/src/thread/foreign.c"];
pub(super) const SCOPED_ATTACHMENTS: &[&str] = &["runtime/src/thread/scoped.c"];
pub(super) const THREADS: &[&str] = &[
    "runtime/src/thread.c",
    "runtime/src/thread/current.c",
    "runtime/src/thread/world.c",
    "runtime/src/thread/collection.c",
    "runtime/src/thread/debug.c",
    "runtime/src/thread/roots.c",
    "runtime/src/thread/transitions.c",
];
pub(super) const CALLBACKS: &[&str] = &["runtime/src/callback.c"];
pub(super) const PLATFORM_COMMON: &[&str] = &["runtime/src/platform/common.c"];

pub(super) const PLATFORM_BUNDLE: &[&str] = &["runtime/src/platform/bundle.c"];
pub(super) const DARWIN_MAPPING_OPS: &str = "-DSCOOP_PLATFORM_MAPPING_OPS=scoop_darwin_mapping_ops";
pub(super) const LINUX_MAPPING_OPS: &str = "-DSCOOP_PLATFORM_MAPPING_OPS=scoop_linux_mapping_ops";
pub(super) const WINDOWS_MAPPING_OPS: &str =
    "-DSCOOP_PLATFORM_MAPPING_OPS=scoop_windows_mapping_ops";
pub(super) const MACHO_METADATA_IMAGE_OPS: &str =
    "-DSCOOP_PLATFORM_METADATA_IMAGE_OPS=scoop_macho_metadata_image_ops";
pub(super) const LINUX_ELF_METADATA_IMAGE_OPS: &str =
    "-DSCOOP_PLATFORM_METADATA_IMAGE_OPS=scoop_linux_elf_metadata_image_ops";
pub(super) const PE_METADATA_IMAGE_OPS: &str =
    "-DSCOOP_PLATFORM_METADATA_IMAGE_OPS=scoop_pe_metadata_image_ops";
pub(super) const PE_AMD64_IMAGE_MACHINE: &str = "-DSCOOP_PE_IMAGE_MACHINE=IMAGE_FILE_MACHINE_AMD64";
pub(super) const OUT_OF_LINE_GC_FORWARDING: &str = "-DSCOOP_PLATFORM_INLINE_GC_FORWARDING=0";
pub(super) const INLINE_GC_FORWARDING: &str = "-DSCOOP_PLATFORM_INLINE_GC_FORWARDING=1";
pub(super) const DARWIN_AARCH64_FRAME_OPS: &str =
    "-DSCOOP_PLATFORM_MANAGED_FRAME_OPS=scoop_darwin_aarch64_managed_frame_ops";
pub(super) const LINUX_AARCH64_FRAME_OPS: &str =
    "-DSCOOP_PLATFORM_MANAGED_FRAME_OPS=scoop_linux_aarch64_managed_frame_ops";
pub(super) const SYSV_AMD64_FRAME_OPS: &str =
    "-DSCOOP_PLATFORM_MANAGED_FRAME_OPS=scoop_sysv_amd64_managed_frame_ops";
pub(super) const WINDOWS_AMD64_FRAME_OPS: &str =
    "-DSCOOP_PLATFORM_MANAGED_FRAME_OPS=scoop_windows_amd64_managed_frame_ops";

pub(super) const UNIX_TRACE: &[&str] = &[
    "runtime/src/stack_trace/symbolize.c",
    "vendor/libbacktrace/dwarf.c",
    "vendor/libbacktrace/fileline.c",
    "vendor/libbacktrace/posix.c",
    "vendor/libbacktrace/sort.c",
    "vendor/libbacktrace/state.c",
    "vendor/libbacktrace/mmapio.c",
    "vendor/libbacktrace/mmap.c",
];
pub(super) const WINDOWS_TRACE: &[&str] = &[
    "runtime/src/stack_trace/windows.c",
    "runtime/src/stack_trace/windows_symbols.c",
];

pub(super) const MODULES: &[&str] = &[
    "runtime/src/startup/modules.c",
    "runtime/src/startup/load.c",
];
pub(super) const DARWIN_OS: &[&str] = &[
    "runtime/src/platform/os/darwin.c",
    "runtime/src/platform/primitives/posix.c",
];
pub(super) const LINUX_OS: &[&str] = &[
    "runtime/src/platform/os/linux.c",
    "runtime/src/platform/primitives/posix.c",
];
pub(super) const LINUX_ELF_LOADED_IMAGE: &[&str] = &["runtime/src/platform/loader/linux_elf.c"];
pub(super) const LINUX_ELF_TRACE_LOADER: &[&str] = &["runtime/src/stack_trace/linux.c"];
pub(super) const MACHO_IMAGE: &[&str] = &["runtime/src/platform/image/macho.c"];
pub(super) const ELF_IMAGE: &[&str] = &["runtime/src/platform/image/elf.c"];
pub(super) const PE_IMAGE: &[&str] = &["runtime/src/platform/image/pe.c"];
pub(super) const WINDOWS_OS: &[&str] = &[
    "runtime/src/platform/os/windows.c",
    "runtime/src/platform/primitives/windows.c",
    "runtime/src/startup/windows_arguments.c",
];
pub(super) const AARCH64: &[&str] = &["runtime/src/platform/arch/aarch64_float_environment.c"];
pub(super) const X86_64: &[&str] = &["runtime/src/platform/arch/x86_64_float_environment.c"];
pub(super) const DARWIN_AARCH64_FRAME: &[&str] = &["runtime/src/platform/frame/darwin_aarch64.c"];
pub(super) const LINUX_AARCH64_FRAME: &[&str] = &["runtime/src/platform/frame/linux_aarch64.c"];
pub(super) const SYSV_AMD64_FRAME: &[&str] = &["runtime/src/platform/frame/sysv_amd64.c"];
pub(super) const WINDOWS_AMD64_VIRTUAL_UNWIND: &[&str] =
    &["runtime/src/platform/frame/windows_amd64_virtual_unwind.c"];

pub(super) const DARWIN_AARCH64_MACHO_MANAGED_ENTRY: &[&str] =
    &["runtime/src/platform/frame/darwin_aarch64_macho.S"];
pub(super) const AAPCS64_ELF_MANAGED_ENTRY: &[&str] = &["runtime/src/platform/frame/aapcs64_elf.S"];
pub(super) const SYSV_AMD64_ELF_MANAGED_ENTRY: &[&str] =
    &["runtime/src/platform/frame/sysv_amd64_elf.S"];
pub(super) const SYSV_AMD64_MACHO_MANAGED_ENTRY: &[&str] =
    &["runtime/src/platform/frame/sysv_amd64_macho.S"];
pub(super) const WIN64_COFF_MANAGED_ENTRY: &[&str] =
    &["runtime/src/platform/frame/windows_amd64_coff_managed_entry.S"];
pub(super) const PROFILING: &[&str] = &[
    "runtime/src/profiling.c",
    "runtime/src/profiling/path.c",
    "runtime/src/profiling/gc.c",
];

pub(super) const WASI_OS: &[&str] = &["runtime/src/platform/os/wasi.c"];
pub(super) const STATIC_IMAGE: &[&str] = &["runtime/src/platform/image/static.c"];
pub(super) const PORTABLE_FLOAT: &[&str] =
    &["runtime/src/platform/arch/portable_float_environment.c"];
pub(super) const DISABLED_TRACE: &[&str] = &["runtime/src/stack_trace/disabled.c"];
pub(super) const EXPLICIT_ENTRIES: &[&str] = &["runtime/src/platform/frame/explicit.c"];
pub(super) const STACK_MAPS: &[&str] = &[
    "runtime/src/image/stackmaps.c",
    "runtime/src/gc_binding/stack_roots.c",
    "runtime/src/gc_binding/stackmap.c",
];
pub(super) const NATIVE_EH: &[&str] = &["runtime/src/eh_personality.c", "runtime/src/eh/lsda.c"];
pub(super) const PHYSICAL_TRACE: &[&str] = &[
    "runtime/src/stack_trace/capture.c",
    "runtime/src/stack_trace/render.c",
];
pub(super) const ELF_TRACE: &[&str] =
    &["runtime/src/stack_trace/elf.c", "vendor/libbacktrace/elf.c"];
pub(super) const MACHO_TRACE: &[&str] = &[
    "runtime/src/stack_trace/macho.c",
    "vendor/libbacktrace/macho.c",
];
