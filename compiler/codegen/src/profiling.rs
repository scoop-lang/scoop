//! LLVM instrumentation mechanics; logical MIR positions belong to the producer.

use std::collections::BTreeSet;
use std::ffi::{CStr, c_char, c_void};

use inkwell::builder::Builder;
use inkwell::intrinsics::Intrinsic;
use inkwell::llvm_sys::core::LLVMDisposeMessage;
use inkwell::llvm_sys::prelude::{LLVMModuleRef, LLVMValueRef};
use inkwell::llvm_sys::target_machine::LLVMTargetMachineRef;
use inkwell::module::{Linkage, Module};
use inkwell::targets::TargetMachine;
use inkwell::values::{AsValueRef, FunctionValue, GlobalValue, IntValue};

use crate::CodegenError;
pub use scoop_profile::IndexedRecord;

/// One physical record for one emitted LIR callable.
pub fn record(function: &scoop_lir::Function) -> scoop_profile::Record {
    use scoop_lir::{Instruction, Terminator};
    let observations: Vec<_> = function
        .blocks
        .iter()
        .flat_map(|(_, block)| block.instructions.iter())
        .filter_map(|instruction| match instruction {
            Instruction::ProfileCounter(counter) => Some(counter),
            _ => None,
        })
        .collect();
    let mut seen = BTreeSet::new();
    let mut repeated = BTreeSet::new();
    for observation in &observations {
        if !seen.insert(&observation.counter) {
            repeated.insert(&observation.counter);
        }
    }
    let body_id =
        scoop_profile::BodyId::from_key(function.execution.callable_body.identity_record().key());
    let owner = observations
        .iter()
        .map(|o| &o.counter)
        .find(|c| c.inlined_at.is_empty() && c.location.body.body == body_id)
        .map(|c| c.location.body);
    let entry = block_observation(&function.blocks[function.entry], &repeated);
    let blocks = function.reverse_postorder().into_iter().filter_map(|id| {
        let block = &function.blocks[id];
        if matches!(block.terminator, Terminator::Br(_))
            && block
                .instructions
                .iter()
                .all(|i| matches!(i, Instruction::ProfileCounter(_)))
        {
            return None;
        }
        Some(if id == function.entry {
            scoop_profile::BlockObservation::Entry
        } else {
            block_observation(block, &repeated).map_or(
                scoop_profile::BlockObservation::Unavailable,
                scoop_profile::BlockObservation::Counter,
            )
        })
    });
    scoop_profile::Record::from_observations(
        function.symbol().into(),
        owner,
        entry,
        observations.iter().copied().cloned(),
        blocks,
        function
            .execution
            .call_targets
            .profile_calls
            .iter()
            .filter_map(|(site, target)| {
                let target = (*target)?;
                (!repeated.contains(site)).then_some((site, target))
            }),
    )
    .with_copy_sites(
        function
            .blocks
            .values()
            .flat_map(|block| &block.instructions)
            .filter_map(|instruction| match instruction {
                Instruction::ByteCopy {
                    profile: scoop_lir::CopySizeProfile::Record(site),
                    ..
                } => Some(site.as_ref()),
                _ => None,
            }),
    )
}

fn block_observation<'a>(
    block: &'a scoop_lir::BasicBlock,
    repeated: &BTreeSet<&scoop_profile::Counter>,
) -> Option<&'a scoop_profile::Counter> {
    use scoop_lir::Instruction;
    // A marker after a potentially exiting instruction cannot describe
    // entry to this block. Cloned markers count all their executions.
    for instruction in block.instructions.iter() {
        match instruction {
            Instruction::ProfileCounter(observation) => {
                if observation.step.get() == 1 && !repeated.contains(&observation.counter) {
                    return Some(&observation.counter);
                }
            }
            Instruction::CopyValue { .. }
            | Instruction::Store { .. }
            | Instruction::LocalAddress { .. }
            | Instruction::LandingPad { .. }
            | Instruction::CleanupPad { .. } => {}
            _ => break,
        }
    }
    None
}

/// Save the same physical layouts used by instruction emission. This is an
/// ordinary compilation result, independent of debug/symbol observations.
pub fn profile_map(module: &scoop_lir::Module, target: &str) -> scoop_profile::ProfileMap {
    scoop_profile::ProfileMap {
        receivers: module.target.meta.receiver_map.clone(),
        schema: scoop_profile::SCHEMA,
        target: target.into(),
        bodies: module.target.meta.profile_bodies.clone(),
        records: module.callable_bodies().map(record).collect(),
    }
}

pub(crate) fn set_reference_unroll(
    branch: inkwell::values::InstructionValue<'_>,
    hint: scoop_profile::LoopUnroll,
) {
    // SAFETY: the freshly emitted instruction is the conditional backedge.
    unsafe { scoop_set_reference_unroll(branch.as_value_ref(), hint.factor()) };
}

pub(crate) fn reference_unroll(branch: inkwell::values::InstructionValue<'_>) -> Option<u64> {
    // SAFETY: the region recognizer has checked that the latch ends in a branch.
    match unsafe { scoop_get_reference_unroll(branch.as_value_ref()) } {
        factor @ (1 | 8) => Some(factor.into()),
        _ => None,
    }
}

pub(crate) fn set_entry_count(function: FunctionValue<'_>, count: u64) {
    unsafe { scoop_set_entry_count(function.as_value_ref(), count) };
}

pub(crate) fn set_program_summary(module: &Module<'_>, summary: &scoop_profile::ProgramSummary) {
    let (Some(total), Ok(blocks), Ok(functions)) = (
        summary.total_count,
        u32::try_from(summary.measured_blocks),
        u32::try_from(summary.measured_functions),
    ) else {
        return;
    };
    if total == 0 {
        return;
    }
    // LLVM copies these scalar percentiles into the module's own context.
    unsafe {
        scoop_set_profile_summary(
            module.as_mut_ptr(),
            total,
            summary.max_count,
            summary.max_internal_count,
            summary.max_function_count,
            blocks,
            functions,
            summary.missing_blocks != 0,
            summary.percentiles.as_ptr(),
            summary.percentiles.len(),
        )
    }
}

unsafe extern "C" {
    fn scoop_set_entry_count(function: LLVMValueRef, count: u64);
    fn scoop_set_reference_unroll(branch: LLVMValueRef, factor: u32);
    fn scoop_get_reference_unroll(branch: LLVMValueRef) -> u32;
    fn scoop_set_profile_summary(
        module: LLVMModuleRef,
        total: u64,
        max_count: u64,
        max_internal: u64,
        max_function: u64,
        blocks: u32,
        functions: u32,
        partial: bool,
        entries: *const scoop_profile::BlockPercentile,
        len: usize,
    );
    fn scoop_lower_profile_counters(module: LLVMModuleRef, target: LLVMTargetMachineRef);
    fn scoop_read_indexed_profile(
        data: *const c_char,
        size: usize,
        context: *mut c_void,
        sink: unsafe extern "C" fn(*mut c_void, *const c_char, usize, u64, *const u64, usize),
        sizes: unsafe extern "C" fn(*mut c_void, *const [u64; 2], usize),
    ) -> *mut c_char;
}

/// One physical counter layout, owned by the function containing its increments.
pub struct LlvmProfileRecord<'ctx> {
    name: GlobalValue<'ctx>,
    intrinsic: FunctionValue<'ctx>,
    hash: IntValue<'ctx>,
    count: IntValue<'ctx>,
    counters: u32,
}

impl<'ctx> LlvmProfileRecord<'ctx> {
    pub fn new(
        module: &Module<'ctx>,
        function: FunctionValue<'ctx>,
        hash: u64,
        counters: u32,
    ) -> Result<Self, CodegenError> {
        if counters == 0 {
            return Err(CodegenError::internal(
                "a profile record needs at least one counter".into(),
            ));
        }
        let context = module.get_context();
        let function_name = function.get_name();
        let bytes = function_name.to_bytes();
        let value = context.const_string(bytes, false);
        let global_name = format!("__profn_{}", function_name.to_string_lossy());
        let name = module.add_global(value.get_type(), None, &global_name);
        name.set_linkage(Linkage::Private);
        name.set_constant(true);
        name.set_initializer(&value);
        let intrinsic = Intrinsic::find("llvm.instrprof.increment.step")
            .and_then(|intrinsic| intrinsic.get_declaration(module, &[]))
            .expect("LLVM 23.1 provides the non-overloaded instrprof increment");
        Ok(Self {
            name,
            intrinsic,
            hash: context.i64_type().const_int(hash, false),
            count: context.i32_type().const_int(u64::from(counters), false),
            counters,
        })
    }

    pub(crate) fn observe_length(
        &self,
        module: &Module<'ctx>,
        builder: &Builder<'ctx>,
        site: u32,
        length: IntValue<'ctx>,
    ) -> Result<(), CodegenError> {
        let intrinsic = Intrinsic::find("llvm.instrprof.value.profile")
            .and_then(|i| i.get_declaration(module, &[]))
            .expect("LLVM memory value profiling intrinsic");
        let kind = self.count.get_type().const_int(1, false); // IPVK_MemOPSize
        let site = self.count.get_type().const_int(u64::from(site), false);
        builder
            .build_call(
                intrinsic,
                &[
                    self.name.as_pointer_value().into(),
                    self.hash.into(),
                    length.into(),
                    kind.into(),
                    site.into(),
                ],
                "",
            )
            .map_err(|e| CodegenError::internal(format!("profile memory size: {e}")))?;
        Ok(())
    }

    pub(crate) fn last_slot(&self) -> u32 {
        self.counters - 1
    }

    pub fn increment(
        &self,
        builder: &Builder<'ctx>,
        index: u32,
        step: std::num::NonZeroU32,
    ) -> Result<(), CodegenError> {
        if index >= self.counters {
            return Err(CodegenError::internal(
                "profile counter index exceeds its layout".into(),
            ));
        }
        builder
            .build_call(
                self.intrinsic,
                &[
                    self.name.as_pointer_value().into(),
                    self.hash.into(),
                    self.count.into(),
                    self.count
                        .get_type()
                        .const_int(u64::from(index), false)
                        .into(),
                    self.hash
                        .get_type()
                        .const_int(u64::from(step.get()), false)
                        .into(),
                ],
                "",
            )
            .map_err(|error| CodegenError::internal(format!("profile increment: {error}")))?;
        Ok(())
    }
}

/// Lower increments to atomic 64-bit updates before normal LLVM optimization.
pub fn lower_counters(module: &Module<'_>, machine: &TargetMachine) {
    // Both handles remain owned by their callers for the entire pass invocation.
    unsafe { scoop_lower_profile_counters(module.as_mut_ptr(), machine.as_mut_ptr()) };
}

/// LLVM initially separates counters from an ODR function for its general
/// inliner. A production callable module has one final physical record; after
/// optimization its ELF contributions must follow the selected callable group.
pub(crate) fn associate_elf_callable_record(
    module: &Module<'_>,
    function_name: &str,
) -> Result<(), CodegenError> {
    let function = module.get_function(function_name).ok_or_else(|| {
        CodegenError::internal(format!(
            "profiled ELF callable `{function_name}` is missing"
        ))
    })?;
    let Some(group) = function.as_global_value().get_comdat() else {
        return Ok(());
    };
    for global in module.get_globals() {
        if global.get_section().is_some_and(|section| {
            matches!(
                section.to_bytes(),
                b"__llvm_prf_cnts"
                    | b"__llvm_prf_data"
                    | b"__llvm_prf_names"
                    | b"__llvm_prf_vals"
                    | b"__llvm_prf_vnds"
            )
        }) {
            global.set_comdat(group);
        }
    }
    Ok(())
}

/// Decode an indexed profile once, preserving all counters including zeros.
pub fn decode_indexed_profile(bytes: &[u8]) -> Result<Vec<IndexedRecord>, CodegenError> {
    let mut records = Vec::<IndexedRecord>::new();
    // LLVM borrows bytes and invokes the sink synchronously. The sink copies
    // each record before the LLVM iterator reuses its storage.
    let error = unsafe {
        scoop_read_indexed_profile(
            bytes.as_ptr().cast(),
            bytes.len(),
            (&raw mut records).cast(),
            collect_record,
            collect_sizes,
        )
    };
    if error.is_null() {
        Ok(records)
    } else {
        let message = unsafe { CStr::from_ptr(error) }
            .to_string_lossy()
            .into_owned();
        unsafe { LLVMDisposeMessage(error) };
        Err(CodegenError::backend_message(format!(
            "indexed instrumentation profile: {message}"
        )))
    }
}

unsafe extern "C" fn collect_record(
    context: *mut c_void,
    name: *const c_char,
    name_len: usize,
    hash: u64,
    counts: *const u64,
    count_len: usize,
) {
    // LLVM owns the callback buffers and guarantees the supplied extents.
    let records = unsafe { &mut *context.cast::<Vec<IndexedRecord>>() };
    let name = if name_len == 0 {
        Vec::new()
    } else {
        unsafe { std::slice::from_raw_parts(name.cast(), name_len) }.to_vec()
    };
    let counts = if count_len == 0 {
        Vec::new()
    } else {
        unsafe { std::slice::from_raw_parts(counts, count_len) }.to_vec()
    };
    records.push(IndexedRecord {
        name,
        hash,
        counts,
        memop_sizes: Vec::new(),
    });
}

unsafe extern "C" fn collect_sizes(context: *mut c_void, pairs: *const [u64; 2], len: usize) {
    // The C++ reader invokes this immediately after the owning record. LLVM's
    // InstrProfValueData consists of two consecutive uint64_t fields.
    let records = unsafe { &mut *context.cast::<Vec<IndexedRecord>>() };
    let pairs = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(pairs, len) }
    };
    records
        .last_mut()
        .expect("owning indexed record")
        .memop_sizes
        .push(pairs.iter().map(|&[value, count]| (value, count)).collect());
}

#[cfg(test)]
#[path = "profiling/tests.rs"]
mod tests;
