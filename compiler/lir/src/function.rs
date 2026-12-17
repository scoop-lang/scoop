use super::*;

mod place;
pub use place::*;

mod identity;
pub use identity::*;

/// A temporary SSA-ish value produced by an instruction.
#[derive(Debug)]
pub struct Temp {
    pub ty: LirType,
}

#[derive(Debug)]
pub struct Function<E = NativeExecution> {
    pub debug_origin: scoop_source::DebugOrigin,
    pub debug_name: String,
    pub debug_variables: Vec<DebugBinding>,
    pub debug_signature: DebugSignature,
    /// Source call effect, independent of the target's collector.
    pub gc_effect: GcEffect,
    pub execution: E,
    /// Function-local call entities. Targets may contain local SSA operands
    /// (for dispatch tables), so their ids are scoped to this function.
    pub call_targets: CallTargets,
    pub locals: Arena<Local>,
    pub temps: Arena<Temp>,
    pub blocks: Arena<BasicBlock>,
    /// Entry block; every function has exactly one.
    pub entry: BlockId,
}

#[derive(Debug)]
pub struct NativeExecution {
    /// Persistent identity and canonical runtime key of this emitted Scoop
    /// machine body. Native/runtime declarations use their own typed targets
    /// and never fabricate a callable-body identity.
    pub callable_body: CallableBodyIdentity,
    /// The sole logical and physical Scoop ABI signature for this definition.
    /// Arguments remain addressable by logical source index (`Value::Param`).
    pub signature: ScoopAbiSignature,
    /// Complete identity relation for every safepoint reference in `blocks`.
    pub safepoints: SafepointIdentities,
}

impl<E> Function<E> {
    /// Dominators precede their uses in every reachable block, including invoke continuations.
    pub fn reverse_postorder(&self) -> Vec<BlockId> {
        let mut visited = vec![false; self.blocks.len()];
        let mut order = Vec::with_capacity(self.blocks.len());
        let mut stack = vec![(self.entry, false)];
        while let Some((block, expanded)) = stack.pop() {
            if expanded {
                order.push(block);
                continue;
            }
            if std::mem::replace(&mut visited[block.into_raw().into_u32() as usize], true) {
                continue;
            }
            stack.push((block, true));
            let successors: Vec<_> = self.blocks[block].terminator.successors().collect();
            stack.extend(successors.into_iter().rev().map(|target| (target, false)));
        }
        order.reverse();
        order
    }
}

impl Function {
    pub fn symbol(&self) -> &str {
        self.execution.callable_body.symbol()
    }

    /// The type of a value in this function.
    pub fn value_ty(&self, globals: &Arena<Global>, value: Value) -> LirType {
        match value {
            Value::ContextKeyCell(_) => RAW_PTR,
            Value::Local(id) => self.locals[id].ty().clone(),
            Value::Temp(id) => self.temps[id].ty.clone(),
            Value::Param(index) => self.execution.signature.arguments()[index as usize]
                .logical_storage_type()
                .clone(),
            Value::IntegerConst(value) => value.scalar_type(),
            Value::FloatConst(value) => LirType::floating(value.kind()),
            Value::MachineScalar(value) => LirType::MachineScalar(value.kind()),
            Value::BoolConst(_) => LirType::I1,
            Value::NullPointer(kind) => LirType::Ptr(kind),
            Value::TypeDescriptor(_) => METADATA_PTR,
            Value::RootScan(_) => METADATA_PTR,
            Value::Global(id) => LirType::Ptr(globals[id].address_kind),
            Value::InitializationUnit(_) => METADATA_PTR,
            Value::CArgumentStorage(_) => RAW_PTR,
        }
    }
}
