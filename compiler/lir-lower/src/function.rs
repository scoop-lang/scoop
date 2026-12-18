use super::*;
use std::collections::HashSet;

mod arrays;
use arrays::Arrays;
mod atomics;
pub(crate) use atomics::atomic_payload;
mod bindings;
mod boxing;
mod c_storage;
mod call;
mod data_borrow;
mod expression;
mod expression_support;
mod fields;
mod floating;
mod globals;
mod interface_checks;
mod interface_queries;
mod interface_tables;
mod interfaces;
mod maybe_uninit;
pub(crate) mod native;
mod objects;
mod operations;
use fields::Fields;
use operations::Operations;
mod places;
mod pointers;
mod scalars;
mod statements;
mod strings;
mod task_context;
mod value_slots;
pub(crate) mod wasm;

use call::LoweredCallDestination;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct MappedLoopHeaderPollTarget {
    block: lir::BlockId,
}

impl MappedLoopHeaderPollTarget {
    pub(super) fn new(block: lir::BlockId) -> Self {
        Self { block }
    }

    pub(super) fn block(self) -> lir::BlockId {
        self.block
    }
}

pub(super) struct LoweredFunction {
    pub(super) function: lir::Function,
    pub(super) loop_header_polls: Vec<MappedLoopHeaderPollTarget>,
    pub(super) pending_safepoints: safepoints::PendingSafepointSites,
}

/// Map a primitive MIR binary operator onto its LIR opcode. Operand and result
/// types come exclusively from the typed MIR expressions.
fn binary_op(op: mir::BinOp) -> lir::BinOp {
    match op {
        mir::BinOp::BoolEq | mir::BinOp::RefEq => lir::BinOp::Eq,
        mir::BinOp::BoolNe | mir::BinOp::RefNe => lir::BinOp::Ne,
        mir::BinOp::MachineEq(kind) => lir::BinOp::MachineEq(machine_scalar_kind(kind)),
    }
}

fn integer_binary_op(op: mir::IntegerBinaryOperator) -> lir::IntegerBinaryOperation {
    match op {
        mir::IntegerBinaryOperator::Add => lir::IntegerBinaryOperation::Add,
        mir::IntegerBinaryOperator::Subtract => lir::IntegerBinaryOperation::Subtract,
        mir::IntegerBinaryOperator::Multiply => lir::IntegerBinaryOperation::Multiply,
        mir::IntegerBinaryOperator::BitAnd => lir::IntegerBinaryOperation::BitwiseAnd,
        mir::IntegerBinaryOperator::BitOr => lir::IntegerBinaryOperation::BitwiseOr,
        mir::IntegerBinaryOperator::BitXor => lir::IntegerBinaryOperation::BitwiseXor,
    }
}

fn integer_div_rem_op(op: mir::SafeIntegerDivRemOperator) -> lir::IntegerDivRemOperation {
    match op {
        mir::SafeIntegerDivRemOperator::Divide => lir::IntegerDivRemOperation::Divide,
        mir::SafeIntegerDivRemOperator::Remainder => lir::IntegerDivRemOperation::Remainder,
    }
}

fn integer_comparison(op: mir::IntegerComparisonOperator) -> lir::IntegerComparison {
    match op {
        mir::IntegerComparisonOperator::LessThan => lir::IntegerComparison::Less,
        mir::IntegerComparisonOperator::LessThanOrEqual => lir::IntegerComparison::LessOrEqual,
        mir::IntegerComparisonOperator::GreaterThan => lir::IntegerComparison::Greater,
        mir::IntegerComparisonOperator::GreaterThanOrEqual => {
            lir::IntegerComparison::GreaterOrEqual
        }
        mir::IntegerComparisonOperator::Equal => lir::IntegerComparison::Equal,
        mir::IntegerComparisonOperator::NotEqual => lir::IntegerComparison::NotEqual,
    }
}

fn integer_shift_op(operation: mir::IntegerShiftOperation) -> lir::IntegerShiftOperation {
    match (operation.value_kind().signedness(), operation.operator()) {
        (_, mir::IntegerShiftOperator::Left) => lir::IntegerShiftOperation::Left,
        (mir::IntegerSignedness::Signed, mir::IntegerShiftOperator::Right) => {
            lir::IntegerShiftOperation::ArithmeticRight
        }
        (mir::IntegerSignedness::Unsigned, mir::IntegerShiftOperator::Right)
        | (mir::IntegerSignedness::Signed, mir::IntegerShiftOperator::UnsignedRight) => {
            lir::IntegerShiftOperation::LogicalRight
        }
        (mir::IntegerSignedness::Unsigned, mir::IntegerShiftOperator::UnsignedRight) => {
            unreachable!("MIR rejects unsigned ushr when constructing its typed operation")
        }
    }
}

// Safepoint placement and liveness live in safepoints.rs.

/// The LIR binding of a MIR local, independent of the slot's storage.
#[derive(Clone, Copy)]
enum LocalSlot {
    Register(lir::TempId),
    Slot(lir::LocalId),
    Param(u32),
}

/// Per-function lowering state: locals, temps, and the basic blocks
/// built so far. Invariant: the `current` block is always unsealed
/// (its terminator is a placeholder); a block is sealed exactly when
/// control flow leaves it. `current_sealed` tracks whether the current
/// block was already sealed (by a `return`, or by a trap call), so
/// structured control flow does not seal it again with a branch.
struct FunctionLowerer<'a, T = Native<'a>> {
    target: T,
    debug_variables: Vec<lir::DebugBinding>,
    current_origin: mir::DebugOrigin,
    module: &'a mir::Module,
    /// Locals of the MIR function being lowered (for local storage and parameters).
    mir_locals: &'a Arena<mir::Local>,
    local_map: HashMap<mir::LocalId, LocalSlot>,
    locals: Arena<lir::Local>,
    temps: Arena<lir::Temp>,
    blocks: Arena<lir::BasicBlock>,
    current: lir::BlockId,
    block_map: HashMap<mir::BlockId, lir::BlockId>,
    current_unwind: Option<lir::BlockId>,
    /// Counters for unique block / hidden-local names.
    block_count: usize,
    returns_void: bool,
    /// Whether the current block was already sealed.
    current_sealed: bool,
}

struct Native<'a> {
    call_targets: lir::CallTargets,
    projection: &'a native::Projection<'a>,
    callable_body: lir::CallableBodyIdentity,
    gc_effect: mir::GcEffect,
    /// An itable adapter belongs to one concrete receiver class.
    known_receiver: Option<(mir::LocalId, mir::ClassId)>,
    interface_tables: interface_tables::TableCache,
    interface_queries: interface_queries::QueryCache,
    loop_boxes: boxing::LoopBoxes,
    /// Sink for ordinary globals such as trap-message C strings.
    globals: &'a mut Arena<lir::Global>,
    cstr_count: u32,
    pending_safepoints: &'a mut safepoints::PendingSafepointSites,
    fresh_results: HashSet<lir::LocalId>,
    argument_slots: value_slots::ArgumentSlots,
    hidden_count: usize,
    /// The shared trap blocks of this function, one per message,
    /// created on first use.
    trap_blocks: HashMap<(String, mir::DebugOrigin), lir::BlockId>,
    trap_messages: HashMap<String, lir::GlobalId>,
    exception_states: HashMap<mir::ExceptionStateId, ExceptionSlots>,
    checks: interface_checks::Plan,
}

#[derive(Clone, Copy)]
struct ExceptionSlots {
    record: lir::LocalId,
    raw: lir::LocalId,
    caught: lir::LocalId,
}

impl<'a> FunctionLowerer<'a> {
    fn array_type_id(&self, class: mir::ClassId) -> lir::ArrayTypeId {
        self.target.projection.array_types[&class]
    }

    fn value_layout(&self, ty: &mir::Type) -> StorageResult<(u64, u64)> {
        let enum_shape = |id: mir::EnumId| {
            Ok(repr_shape(
                self.target.projection.context,
                &self.target.projection.enums[enum_def_id(id)].repr,
            ))
        };
        size_align(self.target.projection.context, self.module, &enum_shape, ty)
    }

    /// Make `block` the current (unsealed) block.
    fn enter(&mut self, block: lir::BlockId) {
        self.current = block;
        self.current_sealed = false;
        self.target.interface_tables.clear();
    }

    fn new_safepoint(&mut self, role: lir::SafepointSiteRole) -> lir::SafepointSiteRef {
        self.target.pending_safepoints.allocate(role)
    }

    /// A fresh hidden slot carrying a short-circuit result across
    /// basic blocks (LIR has no phi nodes; mem2reg removes it).
    fn new_hidden_local(&mut self, ty: lir::LirType) -> StorageResult<lir::LocalId> {
        self.target.hidden_count += 1;
        let value = match storage::native(
            self.target.projection.context,
            ty,
            self.target.projection.structs,
            self.target.projection.enums,
        )? {
            lir::StorageLayout::NonZero(value) => value,
            lir::StorageLayout::ZeroSized(_) => {
                unreachable!("hidden physical storage requires a nonzero ABI value")
            }
        };
        Ok(self.locals.alloc(lir::Local::new(
            format!("$sc.{}", self.target.hidden_count),
            lir::LocalStorage::NonZero(value),
        )))
    }

    /// The transient physical LIR shape of a MIR value type.
    fn value_type(&mut self, ty: &mir::Type) -> lir::LirType {
        lir_type(self.module, ty)
    }
}

impl<T> FunctionLowerer<'_, T> {
    fn new_block(&mut self, base: &str) -> lir::BlockId {
        self.block_count += 1;
        self.blocks.alloc(lir::BasicBlock {
            name: format!("{base}.{}", self.block_count),
            instructions: Default::default(),
            terminator: lir::Terminator::Return { value: None }, // placeholder, see struct docs
            terminator_origin: mir::DebugOrigin::Generated,
        })
    }

    /// Seal the current block with its terminator.
    fn seal(&mut self, terminator: lir::Terminator) {
        self.blocks[self.current].terminator = terminator;
        self.blocks[self.current].terminator_origin = self.current_origin.clone();
        self.current_sealed = true;
    }

    fn store_value(&mut self, binding: mir::LocalId, value: lir::Value) {
        if let LocalSlot::Register(out) = self.local_map[&binding] {
            if value != lir::Value::Temp(out) {
                self.push(lir::Instruction::CopyValue { out, value });
            }
            return;
        }
        let local = self.local_slot(binding);
        if value != lir::Value::Local(local) {
            self.push(lir::Instruction::Store { local, value });
        }
    }

    fn push(&mut self, instruction: lir::Instruction) {
        self.blocks[self.current]
            .instructions
            .push_located(instruction, self.current_origin.clone());
    }

    fn new_temp(&mut self, ty: lir::LirType) -> lir::TempId {
        self.temps.alloc(lir::Temp { ty })
    }

    /// The value of a MIR local: a stack slot load, or the SSA
    /// parameter itself.
    fn local_value(&mut self, local: mir::LocalId) -> lir::Value {
        match self.local_map[&local] {
            LocalSlot::Slot(id) if self.locals[id].storage().needs_value_snapshot() => {
                let out = self.new_temp(self.locals[id].ty().clone());
                self.push(lir::Instruction::CopyValue {
                    out,
                    value: lir::Value::Local(id),
                });
                lir::Value::Temp(out)
            }
            LocalSlot::Slot(id) => lir::Value::Local(id),
            LocalSlot::Register(id) => lir::Value::Temp(id),
            LocalSlot::Param(index) => lir::Value::Param(index),
        }
    }

    /// The stack slot of a MIR local that is stored to. Parameters are
    /// immutable (M3), so stores never target them.
    fn local_slot(&self, local: mir::LocalId) -> lir::LocalId {
        match self.local_map[&local] {
            LocalSlot::Slot(id) => id,
            LocalSlot::Param(_) | LocalSlot::Register(_) => {
                unreachable!("a physical place must have addressable storage")
            }
        }
    }

    fn copy_addressed_parameters(
        &mut self,
        function: &mir::Function,
        address_taken: &HashSet<mir::LocalId>,
        entry: lir::BlockId,
    ) {
        for (index, param) in function.params.iter().enumerate() {
            if address_taken.contains(&param.local) {
                let local = self.local_slot(param.local);
                self.blocks[entry]
                    .instructions
                    .push(lir::Instruction::Store {
                        local,
                        value: lir::Value::Param(index as u32),
                    });
            }
        }
    }
}
