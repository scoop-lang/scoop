//! Physical registration counts from the statepoints LLVM actually lowered.
use super::*;
use inkwell::llvm_sys::prelude::LLVMModuleRef;
use std::ffi::c_void;

#[derive(Debug)]
pub(crate) struct LoweredSafepoints {
    pub(super) roots: BTreeMap<u64, usize>,
}

impl LoweredSafepoints {
    pub(crate) fn site_count(&self) -> usize {
        self.roots.len()
    }

    pub(crate) fn root_count(&self, id: u64) -> Option<usize> {
        self.roots.get(&id).copied()
    }

    pub(crate) fn into_counts(self) -> BTreeMap<u64, usize> {
        self.roots
    }
}

/// Match instruction selection's removal of unused relocations immediately
/// before unreachable. Do not simplify other CFG edges after root planning.
pub(super) fn discard_terminal_relocations(module: &LlvmModule<'_>) {
    for function in module.get_functions() {
        for block in function.get_basic_blocks() {
            let Some(terminal) = block.get_terminator() else {
                continue;
            };
            if terminal.get_opcode() != InstructionOpcode::Unreachable {
                continue;
            }
            let mut previous = terminal.get_previous_instruction();
            while let Some(instruction) = previous {
                if instruction.get_opcode() != InstructionOpcode::Call
                    || instruction.get_first_use().is_some()
                {
                    break;
                }
                // SAFETY: this instruction is a CallBase in verified RS4GC output.
                let call = unsafe { CallSiteValue::new(instruction.as_value_ref()) };
                if call.get_called_fn_value().is_none_or(|callee| {
                    !callee
                        .get_name()
                        .to_bytes()
                        .starts_with(b"llvm.experimental.gc.relocate")
                }) {
                    break;
                }
                previous = instruction.get_previous_instruction();
                instruction.erase_from_basic_block();
            }
        }
    }
}

unsafe extern "C" {
    fn scoop_finalize_statepoint_roots(
        module: LLVMModuleRef,
        explicit_call_slots: bool,
        output: *mut c_void,
        record: unsafe extern "C" fn(*mut c_void, u64, usize),
    );
}

pub(super) fn finalize(module: &LlvmModule<'_>, explicit_call_slots: bool) -> LoweredSafepoints {
    unsafe extern "C" fn record(output: *mut c_void, id: u64, count: usize) {
        // SAFETY: finalize passes its own live map for this synchronous walk.
        let roots = unsafe { &mut *output.cast::<BTreeMap<u64, usize>>() };
        roots.insert(id, count);
    }

    let mut roots = BTreeMap::new();
    // SAFETY: RS4GC has finished. The binding updates its ordinary call roots
    // and reports each retained site without retaining the map or module.
    unsafe {
        scoop_finalize_statepoint_roots(
            module.as_mut_ptr(),
            explicit_call_slots,
            (&raw mut roots).cast(),
            record,
        );
    }
    LoweredSafepoints { roots }
}

pub(super) fn explicit_frames(
    module: &LlvmModule<'_>,
    profile: ValidatedBackendProfile,
) -> Result<LoweredSafepoints, CodegenError> {
    unsafe extern "C" {
        fn scoop_lower_explicit_frames(
            module: LLVMModuleRef,
            wasm: bool,
            use_tls: bool,
        ) -> *mut std::ffi::c_char;
    }
    // SAFETY: the pass runs synchronously on this owned module and returns
    // either null or a diagnostic allocated with LLVMCreateMessage.
    let diagnostic = unsafe {
        scoop_lower_explicit_frames(
            module.as_mut_ptr(),
            profile.lir_target_profile().native_object_format()
                == scoop_lir::NativeObjectFormat::Wasm,
            profile.gc().thread.is_tls(),
        )
    };
    if !diagnostic.is_null() {
        let reason = unsafe { std::ffi::CStr::from_ptr(diagnostic) }
            .to_string_lossy()
            .into_owned();
        unsafe { inkwell::llvm_sys::core::LLVMDisposeMessage(diagnostic) };
        return Err(CodegenError::internal(reason));
    }
    Ok(LoweredSafepoints {
        roots: BTreeMap::new(),
    })
}
