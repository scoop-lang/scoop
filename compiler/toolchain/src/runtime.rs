//! Runtime composition for the implemented targets; no linker or LLVM discovery.
use scoop_lir::{
    BackendLsdaEncodingsV1, BackendRedZoneV1, LirTargetProfile, MachineFrameRecoveryV1,
    NativeObjectFormat, ObjectTargetProfileV1, ProcedureAbi, TargetArchitecture,
};
use scoop_target_data::TargetOs;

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
struct RuntimeComponents {
    os: &'static [&'static str],
    image: &'static [&'static str],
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
    thread_vm_ops_flag: &'static str,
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
        let (os, os_flags, trace, thread_vm_ops_flag): (_, &[_], _, _) = match definition.os {
            TargetOs::Darwin | TargetOs::Ios => (
                sources::DARWIN_OS,
                &["-pthread"],
                sources::UNIX_TRACE,
                sources::DARWIN_THREAD_VM_OPS,
            ),
            TargetOs::Linux | TargetOs::Hmos => (
                sources::LINUX_OS,
                &["-pthread"],
                sources::UNIX_TRACE,
                sources::LINUX_THREAD_VM_OPS,
            ),
            TargetOs::Wasi => (
                sources::WASI_OS,
                &[],
                &[] as &[&str],
                "-DSCOOP_PLATFORM_THREAD_VM_OPS=scoop_wasi_thread_vm_ops",
            ),
            TargetOs::Windows => (
                sources::WINDOWS_OS,
                &["-D__SEH__", "-D_CRT_SECURE_NO_WARNINGS"],
                sources::WINDOWS_TRACE,
                sources::WINDOWS_THREAD_VM_OPS,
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
            (NativeObjectFormat::Elf64 | NativeObjectFormat::Elf32, _) => {
                (sources::ELF_IMAGE, &["-fvisibility=hidden"])
            }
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
                    TargetOs::Linux | TargetOs::Hmos,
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
            thread_vm_ops_flag,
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
        sources::COMMON
            .iter()
            .chain(components.stack_maps)
            .chain(
                if self.target.exception_model() == scoop_lir::TargetExceptionModelV1::Explicit {
                    &[]
                } else {
                    sources::NATIVE_EH
                },
            )
            .chain(components.trace_capture)
            .chain(components.trace_format)
            .chain(if enable_profiling {
                sources::PROFILING
            } else {
                &[]
            })
            .copied()
            .chain(components.trace.iter().copied())
            .chain(components.trace_loader.iter().copied())
            .chain([sources::PLATFORM_BUNDLE])
            .chain(components.os.iter().copied())
            .chain(components.image.iter().copied())
            .chain(components.loaded_image.iter().copied())
            .chain(components.arch.iter().copied())
            .chain(components.frame.iter().copied())
            .chain(components.managed_entry.iter().copied())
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
            .chain(match self.target.procedure_abi() {
                ProcedureAbi::DarwinAarch64 => Some("-DSCOOP_DARWIN_AARCH64_FLOAT=1"),
                ProcedureAbi::SysvAmd64 | ProcedureAbi::Win64 => Some("-DSCOOP_X86_64_FLOAT=1"),
                ProcedureAbi::Aapcs64 | ProcedureAbi::Aapcs32Vfp | ProcedureAbi::WasmBasic => None,
            })
            .chain([
                components.metadata_image_ops_flag,
                components.thread_vm_ops_flag,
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
            .collect()
    }

    pub fn include_directories(self) -> &'static [&'static str] {
        self.components.includes
    }
}
