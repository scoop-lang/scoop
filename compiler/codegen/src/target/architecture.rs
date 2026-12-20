//! LLVM target initialization owned only by the selected LLVM architecture.

use inkwell::targets::{InitializationConfig, Target};
use scoop_lir::LlvmArchitecture;

pub(super) fn initialize(architecture: LlvmArchitecture) -> Result<(), crate::CodegenError> {
    let config = InitializationConfig::default();
    match architecture {
        LlvmArchitecture::Aarch64 => Target::initialize_aarch64(&config),
        #[cfg(llvm_arm)]
        LlvmArchitecture::Arm => Target::initialize_arm(&config),
        #[cfg(llvm_webassembly)]
        LlvmArchitecture::WebAssembly => Target::initialize_webassembly(&config),
        LlvmArchitecture::X86 => Target::initialize_x86(&config),
        #[cfg(not(llvm_arm))]
        LlvmArchitecture::Arm => {
            return Err(
                crate::CodegenError::internal("LLVM SDK lacks the ARM backend".into())
                    .with_code(scoop_source::DiagnosticCode::E2307),
            );
        }
        #[cfg(not(llvm_webassembly))]
        LlvmArchitecture::WebAssembly => {
            return Err(crate::CodegenError::internal(
                "LLVM SDK lacks the WebAssembly backend".into(),
            )
            .with_code(scoop_source::DiagnosticCode::E2307));
        }
    }
    Ok(())
}
