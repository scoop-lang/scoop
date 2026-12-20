//! Emit a callable and select its GC contracts from the same machine instructions.
use super::{CallableCodePlan, CodegenError, PreparedCallableModule, TargetMachine};
use inkwell::memory_buffer::MemoryBuffer;
use inkwell::values::AsValueRef;
use llvm_sys::core::LLVMDisposeMessage;
use llvm_sys::prelude::{LLVMMemoryBufferRef, LLVMModuleRef, LLVMValueRef};
use llvm_sys::target_machine::LLVMTargetMachineRef;
use scoop_lir::{
    CallableConstantKind, DefinitionSymbolPlanV1, NativeObjectFormat, ValidatedLirTargetSelection,
};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{CStr, c_char, c_void};
use std::ptr;

unsafe extern "C" {
    fn scoop_emit_callable_object(
        target: LLVMTargetMachineRef,
        module: LLVMModuleRef,
        owner: LLVMValueRef,
        map: LLVMValueRef,
        output: *mut c_void,
        record: unsafe extern "C" fn(*mut c_void, LLVMValueRef, u64),
        message: *mut *mut c_char,
    ) -> LLVMMemoryBufferRef;
}

// The bytes and their site plan are returned together by the same emission.
pub(super) struct EmittedCallable {
    bytes: Vec<u8>,
    plan: CallableCodePlan,
    pub(super) backend_constants: BTreeSet<CallableConstantKind>,
}

impl EmittedCallable {
    pub(super) fn plan(&self) -> &CallableCodePlan {
        &self.plan
    }

    pub(super) fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

pub(super) fn emit(
    machine: &TargetMachine,
    prepared: PreparedCallableModule<'_>,
    selection: ValidatedLirTargetSelection,
    definition: &DefinitionSymbolPlanV1,
) -> Result<EmittedCallable, CodegenError> {
    unsafe extern "C" fn record(output: *mut c_void, owner: LLVMValueRef, id: u64) {
        // SAFETY: emit supplies this vector for the synchronous assembler run.
        unsafe { &mut *output.cast::<Vec<(LLVMValueRef, u64)>>() }.push((owner, id));
    }

    let target = selection.target();
    if selection.backend().contract().stack_roots == scoop_lir::StackRoots::ExplicitFrames {
        let buffer = machine
            .write_to_memory_buffer(&prepared.llvm, inkwell::targets::FileType::Object)
            .map_err(|e| CodegenError::backend(format!("LLVM object emission: {e}"), e))?;
        return Ok(EmittedCallable {
            bytes: buffer.as_slice().to_vec(),
            plan: CallableCodePlan {
                safepoints: BTreeMap::new(),
                has_unwind: prepared.has_unwind,
            },
            backend_constants: BTreeSet::new(),
        });
    }
    let owner = prepared.owner.as_value_ref();
    let mut sites = Vec::<(LLVMValueRef, u64)>::with_capacity(prepared.lowered.site_count());
    let mut message = ptr::null_mut();
    // SAFETY: the module owns the function and optional map declaration. The
    // target and output vector remain live until the assembler returns.
    let raw = unsafe {
        scoop_emit_callable_object(
            machine.as_mut_ptr(),
            prepared.llvm.as_mut_ptr(),
            owner,
            prepared
                .gc_map
                .map_or(ptr::null_mut(), |map| map.as_value_ref()),
            (&raw mut sites).cast(),
            record,
            &raw mut message,
        )
    };
    if raw.is_null() {
        // SAFETY: the emitter returns an LLVM-owned error message on failure.
        let detail = unsafe { CStr::from_ptr(message) }
            .to_string_lossy()
            .into_owned();
        unsafe { LLVMDisposeMessage(message) };
        return Err(CodegenError::backend_message(format!(
            "LLVM cannot emit a callable object: {detail}"
        )));
    }
    // SAFETY: the successful call transfers ownership of this LLVM buffer.
    let buffer = unsafe { MemoryBuffer::new(raw) };
    let mut safepoints = BTreeMap::new();
    for (actual_owner, id) in sites {
        let error = |reason| {
            CodegenError::internal(format!("machine SafepointId {id} {reason}"))
                .with_code(scoop_source::DiagnosticCode::ICE1101)
        };
        if actual_owner != owner {
            return Err(error("changed its callable owner"));
        }
        let count = prepared
            .lowered
            .root_count(id)
            .ok_or_else(|| error("has no lowered root contract"))?;
        if safepoints.insert(id, count).is_some() {
            return Err(error("was emitted more than once"));
        }
    }
    let mut bytes = buffer.as_slice().to_vec();
    if target.native_object_format() == NativeObjectFormat::Coff64 {
        crate::coff_object::merge_callable_constants(&mut bytes, target.object_target())?;
    }
    let backend_constants = crate::callable_constants::present(&bytes, target, definition)?;
    Ok(EmittedCallable {
        bytes,
        backend_constants,
        plan: CallableCodePlan {
            safepoints,
            has_unwind: prepared.has_unwind,
        },
    })
}
