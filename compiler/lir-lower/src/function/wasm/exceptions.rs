//! Store each exception state in a traced local. A local throw can branch
//! directly to the pad. A call may receive the same payload via try_table.
use super::*;
use lir::wasm::{Component, HeapRef};

pub(super) struct Handlers {
    pub states: HashMap<mir::ExceptionStateId, lir::LocalId>,
    pads: HashMap<lir::BlockId, lir::LocalId>,
}

impl Handlers {
    pub(super) fn new(
        function: &mir::Function,
        projection: &Projection,
        locals: &mut Arena<lir::Local>,
        blocks: &HashMap<mir::BlockId, lir::BlockId>,
    ) -> StorageResult<Self> {
        let mut states = HashMap::new();
        for (state, _) in function.body.exception_states.iter() {
            let heap = projection
                .throwable
                .ok_or(Invalid("missing Throwable for handler"))?;
            let r = HeapRef {
                heap,
                nullable: false,
            };
            let local = locals.alloc(lir::Local::new(
                "$exception",
                lir::LocalStorage::Wasm {
                    ty: lir::LirType::EngineRef(r),
                    place: Place::Components(vec![Component::Ref(r)]),
                },
            ));
            states.insert(state, local);
        }
        let mut pads = HashMap::new();
        for (id, block) in function.body.blocks.iter() {
            for stmt in &block.statements {
                if let mir::StatementKind::Eh(mir::EhStatement::LandingPad { state, .. }) =
                    stmt.kind
                {
                    pads.insert(blocks[&id], states[&state]);
                }
            }
        }
        Ok(Self { states, pads })
    }
    fn slot(&self, unwind: lir::BlockId) -> StorageResult<lir::LocalId> {
        self.pads
            .get(&unwind)
            .copied()
            .ok_or(Invalid("exceptional edge without a landing pad"))
    }
}

impl FunctionLowerer<'_, Wasm<'_>> {
    pub(super) fn exception_action(&mut self, action: &mir::EhStatement) -> StorageResult<()> {
        use mir::EhStatement as E;
        match *action {
            E::Forward {
                source,
                destination,
            } => self.push(lir::Instruction::Store {
                local: self.target.exceptions.states[&destination],
                value: lir::Value::Local(self.target.exceptions.states[&source]),
            }),
            // The exceptional edge initializes the local. Engine catches do
            // not enter a native catch stack or require an end-catch call.
            E::LandingPad { .. } | E::BeginCatch { .. } | E::EndCatch => return Ok(()),
        }
        Ok(())
    }

    pub(super) fn raise(
        &mut self,
        exception: lir::Value,
        unwind: Option<mir::BlockId>,
    ) -> StorageResult<()> {
        if let Some(block) = unwind {
            let dest = self.block_map[&block];
            let local = self.target.exceptions.slot(dest)?;
            self.push(lir::Instruction::Store {
                local,
                value: exception,
            });
            self.seal(lir::Terminator::Br(dest));
        } else {
            let tag = self
                .target
                .projection
                .throwable
                .ok_or(Invalid("missing Throwable for throw"))?;
            self.emit(Operation::Raise { exception, tag });
            self.seal(lir::Terminator::Unreachable);
        }
        Ok(())
    }

    pub(super) fn finish_protected_block(&mut self) -> StorageResult<()> {
        let Some(unwind) = self.current_unwind else {
            return Ok(());
        };
        if self.blocks[self.current].instructions.iter().any(|i| {
            matches!(
                i,
                lir::Instruction::Wasm(Operation::Call { .. } | Operation::Dispatch { .. })
            )
        }) {
            let normal = self.new_block("try.normal");
            let exception = self.target.exceptions.slot(unwind)?;
            self.seal(lir::Terminator::WasmTry {
                normal,
                unwind,
                exception,
            });
            self.current = normal;
            self.current_sealed = false;
        }
        Ok(())
    }
}
