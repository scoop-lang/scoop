use super::*;
use enc::BlockType::Empty;
use lir::Terminator as T;

impl Writer<'_> {
    pub(super) fn control(&mut self) -> Result<(), Error> {
        let f = self.function;
        let frame = f.execution.frame_size;
        if frame > 0 {
            // Reserve address zero even when the linear stack is full.
            self.op(Op::GlobalGet(0));
            self.op(Op::I32Const(frame as i32));
            self.op(Op::I32LeU);
            self.op(Op::If(Empty));
            self.op(Op::Unreachable);
            self.op(Op::End);
            self.op(Op::GlobalGet(0));
            self.op(Op::I32Const(frame as i32));
            self.op(Op::I32Sub);
            self.op(Op::GlobalSet(0));
        }
        let order = f.reverse_postorder();
        let mut position = la_arena::ArenaMap::default();
        for (i, &id) in order.iter().enumerate() {
            position.insert(id, index(i)?);
        }
        let cyclic = order.iter().any(|&id| {
            f.blocks[id]
                .terminator
                .successors()
                .any(|next| position[next] <= position[id])
        });
        let count = index(order.len())?;
        let pc = if cyclic {
            let pc = index(self.types.len())?;
            self.types.push(MemberType::I32);
            self.op(Op::Loop(Empty));
            for _ in 0..count {
                self.op(Op::Block(Empty));
            }
            self.op(Op::LocalGet(pc));
            self.op(Op::BrTable(
                (0..count - 1).collect::<Vec<_>>().into(),
                count - 1,
            ));
            self.op(Op::End);
            Some(pc)
        } else {
            for _ in 1..count {
                self.op(Op::Block(Empty));
            }
            None
        };
        for &id in &order {
            let block = &f.blocks[id];
            let i = position[id];
            if i > 0 {
                self.op(Op::End);
            }
            for instruction in block.instructions.iter() {
                self.instruction(instruction)?;
            }
            let branch = |w: &mut Self, dest: lir::BlockId, conditional: bool| {
                let j = position[dest];
                if let Some(pc) = pc {
                    if conditional {
                        w.op(Op::If(Empty));
                    }
                    w.op(Op::I32Const(j as i32));
                    w.op(Op::LocalSet(pc));
                    w.op(Op::Br(count - 1 - i + u32::from(conditional)));
                    if conditional {
                        w.op(Op::End);
                    }
                } else if conditional {
                    w.op(Op::BrIf(j - i - 1));
                } else if j != i + 1 {
                    w.op(Op::Br(j - i - 1));
                }
            };
            match block.terminator {
                T::Return { value } => {
                    if let Some(v) = value {
                        self.value(v)?;
                        self.convert(f.execution.signature.result.conversion);
                    }
                    if frame > 0 {
                        self.op(Op::GlobalGet(0));
                        self.op(Op::I32Const(frame as i32));
                        self.op(Op::I32Add);
                        self.op(Op::GlobalSet(0));
                    }
                    self.op(Op::Return);
                }
                T::Br(dest) => branch(self, dest, false),
                T::CondBr {
                    cond,
                    then_block,
                    else_block,
                    ..
                } => {
                    self.value(cond)?;
                    branch(self, then_block, true);
                    branch(self, else_block, false);
                }
                T::Unreachable => self.op(Op::Unreachable),
                ref other => {
                    return Err(Error::InvalidBody(format!(
                        "invalid Wasm terminator {other:?}"
                    )));
                }
            }
        }
        if cyclic {
            self.op(Op::End);
            self.op(Op::Unreachable);
        }
        Ok(())
    }
}
