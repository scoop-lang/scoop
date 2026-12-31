//! Runtime composition for the implemented targets; no linker or LLVM discovery.
use scoop_lir::{
    BackendLsdaEncodingsV1, BackendRedZoneV1, LirTargetProfile, MachineFrameRecoveryV1,
    NativeObjectFormat, ObjectTargetProfileV1, ProcedureAbi, TargetArchitecture,
};
use scoop_target_data::{MutatorStorage, TargetOs};

#[cfg(all(test, target_os = "macos"))]
mod darwin_tests;
#[cfg(test)]
mod selection_tests;
mod sources;
#[cfg(all(test, windows, target_arch = "x86_64"))]
mod windows_tests;
#[cfg(all(test, windows, target_arch = "x86_64"))]
mod windows_trace_tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ValidatedRuntimeBuildProfile {
    target: LirTargetProfile,
    components: RuntimeComponents,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CollectorExecution {
    Serial,
    Pool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RuntimeComponents {
    os: &'static [&'static str],
    image: &'static [&'static str],
    storage: MutatorStorage,
    execution: CollectorExecution,
    foreign_threads: &'static [&'static str],
    modules: &'static [&'static str],
    loaded_image: &'static [&'static str],
    arch: &'static [&'static str],
    frame: &'static [&'static str],
    managed_entry: &'static [&'static str],
    stack_maps: &'static [&'static str],
    trace_capture: &'static [&'static str],
    trace_format: &'static [&'static str],
    trace: &'static [&'static str],
    trace_loader: &'static [&'static str],
    metadata_image_ops_flag: &'static str,
    mapping_ops_flag: &'static str,
    managed_frame_ops_flag: &'static str,
    c_long_size_flag: &'static str,
    gc_forwarding_flag: &'static str,
    lsda: Option<BackendLsdaEncodingsV1>,
    os_flags: &'static [&'static str],
    image_flags: &'static [&'static str],
    frame_flags: &'static [&'static str],
    includes: &'static [&'static str],
}

impl ValidatedRuntimeBuildProfile {
    pub fn for_target(target: LirTargetProfile) -> Result<Self, crate::ToolchainError> {
        let definition = scoop_target_data::definition(target.id())
            .filter(|definition| definition.selection.target() == target)
            .ok_or_else(|| {
                crate::ToolchainError::new(
                    scoop_source::DiagnosticCode::E2307,
                    format!("unsupported runtime target {target:?}"),
                )
            })?;
        let (os, os_flags, trace, mapping_ops_flag): (_, &[_], _, _) = match definition.os {
            TargetOs::Darwin | TargetOs::Ios => (
                sources::DARWIN_OS,
                &["-pthread"],
                sources::UNIX_TRACE,
                sources::DARWIN_MAPPING_OPS,
            ),
            TargetOs::Linux | TargetOs::Hmos | TargetOs::Android => (
                sources::LINUX_OS,
                &["-pthread"],
                sources::UNIX_TRACE,
                sources::LINUX_MAPPING_OPS,
            ),
            TargetOs::Wasi => (
                sources::WASI_OS,
                &[],
                &[] as &[&str],
                "-DSCOOP_PLATFORM_MAPPING_OPS=scoop_wasi_mapping_ops",
            ),
            TargetOs::Windows => (
                sources::WINDOWS_OS,
                &["-D__SEH__", "-D_CRT_SECURE_NO_WARNINGS"],
                sources::WINDOWS_TRACE,
                sources::WINDOWS_MAPPING_OPS,
            ),
        };
        let c_long_size_flag = match definition.data_model.c_long_size_bytes() {
            4 => "-DSCOOP_TARGET_LONG_SIZE=4",
            8 => "-DSCOOP_TARGET_LONG_SIZE=8",
            size => {
                return Err(crate::ToolchainError::new(
                    scoop_source::DiagnosticCode::E2307,
                    format!("unsupported target C long size {size}"),
                ));
            }
        };
        let gc_forwarding_flag = match definition.runtime_tuning {
            scoop_target_data::RuntimeTuning::OutOfLineGcForwarding => {
                sources::OUT_OF_LINE_GC_FORWARDING
            }
            scoop_target_data::RuntimeTuning::InlineGcForwarding => sources::INLINE_GC_FORWARDING,
        };
        let (image, image_flags): (_, &[_]) = match (
            target.native_object_format(),
            target.object_target().machine(),
        ) {
            (NativeObjectFormat::Wasm, _) => (sources::STATIC_IMAGE, &[]),
            (NativeObjectFormat::MachO64, _) => (sources::MACHO_IMAGE, &[]),
            (NativeObjectFormat::Elf64 | NativeObjectFormat::Elf32, _) => (sources::ELF_IMAGE, &[]),
            (NativeObjectFormat::Coff64, scoop_lir::ObjectMachineV1::X86_64) => {
                (sources::PE_IMAGE, &[sources::PE_AMD64_IMAGE_MACHINE])
            }
            (NativeObjectFormat::Coff64, machine) => {
                return Err(crate::ToolchainError::new(
                    scoop_source::DiagnosticCode::E2307,
                    format!("no runtime PE image parser for {machine:?}"),
                ));
            }
        };
        let (loaded_image, trace_loader, metadata_image_ops_flag): (&[&str], &[&str], &str) =
            match (definition.os, target.native_object_format()) {
                (TargetOs::Wasi, NativeObjectFormat::Wasm) => (
                    &[],
                    &[],
                    "-DSCOOP_PLATFORM_METADATA_IMAGE_OPS=scoop_static_metadata_image_ops",
                ),
                (
                    TargetOs::Linux | TargetOs::Hmos | TargetOs::Android,
                    NativeObjectFormat::Elf64 | NativeObjectFormat::Elf32,
                ) => (
                    sources::LINUX_ELF_LOADED_IMAGE,
                    sources::LINUX_ELF_TRACE_LOADER,
                    sources::LINUX_ELF_METADATA_IMAGE_OPS,
                ),
                (TargetOs::Darwin | TargetOs::Ios, NativeObjectFormat::MachO64) => {
                    (&[], &[], sources::MACHO_METADATA_IMAGE_OPS)
                }
                (TargetOs::Windows, NativeObjectFormat::Coff64) => {
                    (&[], &[], sources::PE_METADATA_IMAGE_OPS)
                }
                _ => {
                    return Err(crate::ToolchainError::new(
                        scoop_source::DiagnosticCode::E2307,
                        "no runtime loader adapters for the selected OS and object format".into(),
                    ));
                }
            };
        let arch = match target.architecture() {
            TargetArchitecture::Armv7 | TargetArchitecture::Wasm32 => sources::PORTABLE_FLOAT,
            TargetArchitecture::Aarch64 => sources::AARCH64,
            TargetArchitecture::X86_64 => sources::X86_64,
        };
        let backend = definition.selection.backend().contract();
        let (frame, managed_frame_ops_flag) = match backend.stack_roots.machine_frame() {
            None => (&[] as &[&str], "-DSCOOP_EXPLICIT_FRAMES=1"),
            Some(MachineFrameRecoveryV1::DarwinAarch64Fixed) => (
                sources::DARWIN_AARCH64_FRAME,
                sources::DARWIN_AARCH64_FRAME_OPS,
            ),
            Some(MachineFrameRecoveryV1::LinuxAarch64Fixed) => (
                sources::LINUX_AARCH64_FRAME,
                sources::LINUX_AARCH64_FRAME_OPS,
            ),
            Some(MachineFrameRecoveryV1::SysvAmd64Fixed) => {
                (sources::SYSV_AMD64_FRAME, sources::SYSV_AMD64_FRAME_OPS)
            }
            Some(MachineFrameRecoveryV1::WindowsAmd64VirtualUnwind) => (
                sources::WINDOWS_AMD64_VIRTUAL_UNWIND,
                sources::WINDOWS_AMD64_FRAME_OPS,
            ),
        };
        let frame_flags: &[_] = match (backend.red_zone, target.architecture()) {
            (BackendRedZoneV1::Disabled, TargetArchitecture::X86_64) => &["-mno-red-zone"],
            // Linux AAPCS64 already forbids a red zone. GCC has no AArch64 flag for it.
            _ => &[],
        };
        let physical = backend.stack_roots.machine_frame().is_some();
        let managed_entry = if !physical {
            sources::EXPLICIT_ENTRIES
        } else {
            match (target.procedure_abi(), target.object_target()) {
                (ProcedureAbi::DarwinAarch64, ObjectTargetProfileV1::MachOAarch64) => {
                    sources::DARWIN_AARCH64_MACHO_MANAGED_ENTRY
                }
                (ProcedureAbi::Aapcs64, ObjectTargetProfileV1::ElfAarch64) => {
                    sources::AAPCS64_ELF_MANAGED_ENTRY
                }
                (ProcedureAbi::SysvAmd64, ObjectTargetProfileV1::MachOX86_64) => {
                    sources::SYSV_AMD64_MACHO_MANAGED_ENTRY
                }
                (ProcedureAbi::SysvAmd64, ObjectTargetProfileV1::ElfX86_64) => {
                    sources::SYSV_AMD64_ELF_MANAGED_ENTRY
                }
                (ProcedureAbi::Win64, ObjectTargetProfileV1::CoffAmd64) => {
                    sources::WIN64_COFF_MANAGED_ENTRY
                }
                _ => {
                    return Err(crate::ToolchainError::new(
                        scoop_source::DiagnosticCode::E2307,
                        "no runtime ManagedEntry for the selected procedure ABI and object target"
                            .into(),
                    ));
                }
            }
        };
        let trace_format: &[&str] = match target.native_object_format() {
            NativeObjectFormat::Elf32 | NativeObjectFormat::Elf64 => sources::ELF_TRACE,
            NativeObjectFormat::MachO64 => sources::MACHO_TRACE,
            NativeObjectFormat::Coff64 | NativeObjectFormat::Wasm => &[],
        };
        let components = RuntimeComponents {
            os,
            image,
            loaded_image,
            storage: definition.mutator_storage(),
            execution: match definition.os {
                TargetOs::Wasi => CollectorExecution::Serial,
                TargetOs::Darwin
                | TargetOs::Ios
                | TargetOs::Linux
                | TargetOs::Hmos
                | TargetOs::Android
                | TargetOs::Windows => {
                    if cfg!(feature = "gc-serial") {
                        CollectorExecution::Serial
                    } else {
                        CollectorExecution::Pool
                    }
                }
            },
            foreign_threads: match definition.os {
                TargetOs::Darwin
                | TargetOs::Ios
                | TargetOs::Linux
                | TargetOs::Hmos
                | TargetOs::Android => sources::PTHREAD_ATTACHMENTS,
                TargetOs::Windows | TargetOs::Wasi => sources::SCOPED_ATTACHMENTS,
            },
            modules: match definition.os {
                TargetOs::Darwin
                | TargetOs::Ios
                | TargetOs::Linux
                | TargetOs::Hmos
                | TargetOs::Android
                | TargetOs::Windows => sources::MODULES,
                TargetOs::Wasi => &[],
            },
            arch,
            frame,
            managed_entry,
            stack_maps: if physical { sources::STACK_MAPS } else { &[] },
            trace_capture: if physical {
                sources::PHYSICAL_TRACE
            } else {
                sources::DISABLED_TRACE
            },
            trace_format: if physical { trace_format } else { &[] },
            trace: if physical { trace } else { &[] },
            trace_loader: if physical { trace_loader } else { &[] },
            metadata_image_ops_flag,
            mapping_ops_flag,
            managed_frame_ops_flag,
            c_long_size_flag,
            gc_forwarding_flag,
            lsda: backend.lsda,
            os_flags,
            image_flags,
            frame_flags,
            includes: &["include", "src"],
        };
        Ok(Self { target, components })
    }

    pub const fn canonical_triple(self) -> &'static str {
        self.target.contract().canonical_triple()
    }

    pub fn runtime_sources(self, enable_profiling: bool) -> Vec<&'static str> {
        let components = self.components;
        let unwind = match self.target.exception_model() {
            scoop_lir::TargetExceptionModelV1::Explicit => &[][..],
            _ => sources::NATIVE_EH,
        };
        [
            sources::NATIVE_SERVICES,
            sources::STARTUP,
            sources::OBJECTS,
            sources::EXCEPTIONS,
            sources::INITIALIZATION,
            sources::IMAGES,
            sources::GC_ENTRIES,
            sources::ALLOCATION,
            sources::MUTATOR_BINDING,
            sources::COLLECTION,
            match components.execution {
                CollectorExecution::Serial => sources::SERIAL_EXECUTION,
                CollectorExecution::Pool => sources::POOL_EXECUTION,
            },
            sources::UPDATE,
            sources::SCANNING,
            sources::REMEMBERED,
            sources::EVACUATION_PLAN,
            sources::GC_STATISTICS,
            sources::RECLAMATION,
            sources::HEAP,
            sources::ROOTS,
            sources::THREADS,
            components.foreign_threads,
            sources::CALLBACKS,
            sources::PLATFORM_COMMON,
            components.stack_maps,
            unwind,
            components.trace_capture,
            components.trace_format,
            if enable_profiling {
                sources::PROFILING
            } else {
                &[]
            },
            components.trace,
            components.trace_loader,
            sources::PLATFORM_BUNDLE,
            components.os,
            components.modules,
            components.image,
            components.loaded_image,
            components.arch,
            components.frame,
            components.managed_entry,
        ]
        .into_iter()
        .flatten()
        .copied()
        .collect()
    }

    pub fn runtime_c_flags(self) -> Vec<String> {
        let components = self.components;
        let lsda = components.lsda;

        components
            .os_flags
            .iter()
            .copied()
            .chain(["-fno-omit-frame-pointer", "-fno-optimize-sibling-calls"])
            .chain(components.frame_flags.iter().copied())
            .chain(components.image_flags.iter().copied())
            .chain(
                (components.storage == MutatorStorage::Single)
                    .then_some("-DSCOOP_SINGLE_MUTATOR=1"),
            )
            .chain(
                (components.execution == CollectorExecution::Serial)
                    .then_some("-DSCOOP_GC_SERIAL=1"),
            )
            .chain((!components.modules.is_empty()).then_some("-DSCOOP_RUNTIME_MODULES=1"))
            .chain(match self.target.procedure_abi() {
                ProcedureAbi::DarwinAarch64 => Some("-DSCOOP_DARWIN_AARCH64_FLOAT=1"),
                ProcedureAbi::SysvAmd64 | ProcedureAbi::Win64 => Some("-DSCOOP_X86_64_FLOAT=1"),
                ProcedureAbi::Aapcs64 | ProcedureAbi::Aapcs32Vfp | ProcedureAbi::WasmBasic => None,
            })
            .chain([
                components.metadata_image_ops_flag,
                components.mapping_ops_flag,
                components.managed_frame_ops_flag,
            ])
            .map(str::to_owned)
            .chain([format!(
                "-DSCOOP_TARGET_POINTER_SIZE={}",
                self.target.data_pointer().layout().size_bytes()
            )])
            .chain(
                (self.target.exception_model() == scoop_lir::TargetExceptionModelV1::Explicit)
                    .then(|| "-DSCOOP_EXPLICIT_EH=1".to_owned()),
            )
            .chain([components.c_long_size_flag, components.gc_forwarding_flag].map(str::to_owned))
            .chain(lsda.into_iter().flat_map(|lsda| {
                let omitted_type_table = lsda.omitted_type_table.unwrap_or(0xff);
                [
                    format!("-DSCOOP_EH_LP_START_ENCODING={:#04x}", lsda.lp_start),
                    format!("-DSCOOP_EH_TTYPE_ENCODING={:#04x}", lsda.type_table),
                    format!("-DSCOOP_EH_CALL_SITE_ENCODING={:#04x}", lsda.call_site),
                    format!("-DSCOOP_EH_OMITTED_TTYPE_ENCODING={omitted_type_table:#04x}"),
                ]
            }))
            .chain(self.gc_layout_flags())
            .collect()
    }

    fn gc_layout_flags(self) -> impl Iterator<Item = String> {
        use scoop_lir::gc_layout::{self, IMMIX};
        let pointer_bytes = self.target.data_pointer().layout().size_bytes() as u32;
        let map = gc_layout::PageMapLayout::for_pointer_bytes(pointer_bytes);
        [
            ("RUNTIME_ABI_VERSION", scoop_lir::RUNTIME_ABI_VERSION),
            ("GC_HEADER_SIZE", self.target.object_header_layout().size()),
            ("GC_WORD_OFFSET", self.target.object_gc_word_offset()),
            ("GC_PIN_INDEX_SHIFT", u64::from(gc_layout::PIN_INDEX_SHIFT)),
            (
                "GC_ALLOCATION_COUNTERS_OFFSET",
                scoop_lir::ALLOCATION_COUNTERS_OFFSET,
            ),
            ("GC_REGION_SHIFT", u64::from(gc_layout::REGION_SHIFT)),
            ("GC_CHUNK_SHIFT", u64::from(gc_layout::CHUNK_SHIFT)),
            ("GC_RADIX_BITS", u64::from(map.radix_bits)),
            ("GC_RADIX_LEVELS", u64::from(map.levels)),
            ("GC_LINE_SHIFT", u64::from(gc_layout::LINE_SHIFT)),
            ("GC_BLOCK_SHIFT", u64::from(IMMIX.block_shift())),
            ("GC_CARD_SHIFT", u64::from(IMMIX.card_shift())),
        ]
        .into_iter()
        .map(|(name, value)| format!("-DSCOOP_{name}={value}"))
    }

    pub fn include_directories(self) -> &'static [&'static str] {
        self.components.includes
    }
}
