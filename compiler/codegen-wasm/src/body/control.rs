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
        if let Some(stable) = f.execution.stable {
            self.enter_stable(stable);
        }
        let cleanup = frame > 0 || f.execution.stable.is_some();
        if cleanup {
            // A frame owns this stack interval until *any* exceptional exit.
            // Forward the untouched exnref, without treating host errors as Scoop values.
            self.op(Op::Block(enc::BlockType::Result(enc::ValType::EXNREF)));
            self.op(Op::TryTable(
                Empty,
                vec![enc::Catch::AllRef { label: 0 }].into(),
            ));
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
            if let T::WasmTry { exception, .. } = block.terminator {
                let slot = self.locals[exception].start;
                let MemberType::Ref(tag) = self.types[slot as usize] else {
                    return Err(Error::InvalidSignature("expected exception slot"));
                };
                self.code.push(Fragment::Catch(tag.heap));
            }
            for instruction in block.instructions.iter() {
                self.instruction(instruction)?;
            }
            let branch = |w: &mut Self, dest: lir::BlockId, conditional: bool, depth: u32| {
                let j = position[dest];
                if let Some(pc) = pc {
                    if conditional {
                        w.op(Op::If(Empty));
                    }
                    w.op(Op::I32Const(j as i32));
                    w.op(Op::LocalSet(pc));
                    w.op(Op::Br(count - 1 - i + u32::from(conditional) + depth));
                    if conditional {
                        w.op(Op::End);
                    }
                } else if conditional {
                    w.op(Op::BrIf(j - i - 1 + depth));
                } else if j != i + 1 || depth != 0 {
                    w.op(Op::Br(j - i - 1 + depth));
                }
            };
            match block.terminator {
                T::Return { value } => {
                    if let Some(v) = value {
                        self.value(v)?;
                        self.convert(f.execution.signature.result.conversion);
                    }
                    if let Some(stable) = f.execution.stable {
                        self.complete_step(
                            stable,
                            value.ok_or(Error::InvalidSignature("missing coroutine step"))?,
                        )?;
                    }
                    if frame > 0 {
                        self.release_frame(frame);
                    }
                    self.op(Op::Return);
                }
                T::Br(dest) => branch(self, dest, false, 0),
                T::CondBr {
                    cond,
                    then_block,
                    else_block,
                    ..
                } => {
                    self.value(cond)?;
                    branch(self, then_block, true, 0);
                    branch(self, else_block, false, 0);
                }
                T::WasmTry {
                    normal,
                    unwind,
                    exception,
                } => {
                    branch(self, normal, false, 2);
                    self.op(Op::End);
                    self.op(Op::Unreachable);
                    self.op(Op::End);
                    self.op(Op::LocalSet(self.locals[exception].start));
                    branch(self, unwind, false, 0);
                }
                T::Switch {
                    value,
                    ref cases,
                    otherwise,
                    ..
                } => {
                    let wide = match value {
                        Value::MachineScalar(_) => true,
                        Value::IntegerConst(v) => v.kind().width() == lir::IntegerWidth::W64,
                        _ => self
                            .slots(value)
                            .is_some_and(|r| self.types[r.start as usize] == MemberType::I64),
                    };
                    for &(bits, dest) in cases {
                        self.value(value)?;
                        if wide {
                            self.op(Op::I64Const(bits as i64));
                            self.op(Op::I64Eq);
                        } else {
                            self.op(Op::I32Const(bits as i32));
                            self.op(Op::I32Eq);
                        }
                        branch(self, dest, true, 0);
                    }
                    branch(self, otherwise, false, 0);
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
        if cleanup {
            self.op(Op::End);
            self.op(Op::Unreachable);
            self.op(Op::End);
            if frame > 0 {
                self.release_frame(frame);
            }
            if let Some(stable) = f.execution.stable {
                self.release_stable(stable);
            }
            self.op(Op::ThrowRef);
        }
        Ok(())
    }
    fn release_frame(&mut self, frame: u32) {
        self.op(Op::GlobalGet(0));
        self.op(Op::I32Const(frame as i32));
        self.op(Op::I32Add);
        self.op(Op::GlobalSet(0));
    }
}
