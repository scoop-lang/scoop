use super::*;
use enc::BlockType::Empty;
use lir::Terminator as T;

mod regions;

impl Writer<'_> {
    pub(super) fn reserve_frame(&mut self, frame: u32) {
        if frame > 0 {
            // Reserve address zero even when the linear stack is full.
            self.code.push(Fragment::StackLoad);
            self.op(Op::I32Const(frame as i32));
            self.op(Op::I32LeU);
            self.op(Op::If(Empty));
            self.op(Op::Unreachable);
            self.op(Op::End);
            self.code.push(Fragment::StackLoad);
            self.op(Op::I32Const(frame as i32));
            self.op(Op::I32Sub);
            self.code.push(Fragment::StackStore);
        }
    }
    pub(super) fn control(&mut self) -> Result<(), Error> {
        let f = self.function;
        let frame = f.execution.frame_size;
        self.reserve_frame(frame);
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
        self.structured()?;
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
    fn basic_block(&mut self, id: lir::BlockId, labels: &regions::Labels) -> Result<(), Error> {
        let f = self.function;
        let frame = f.execution.frame_size;
        let block = &f.blocks[id];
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
            T::Br(dest) => labels.branch(self, dest, false, 0),
            T::CondBr {
                cond,
                then_block,
                else_block,
                ..
            } => {
                self.value(cond)?;
                labels.branch(self, then_block, true, 0);
                labels.branch(self, else_block, false, 0);
            }
            T::WasmTry {
                normal,
                unwind,
                exception,
            } => {
                labels.branch(self, normal, false, 2);
                self.op(Op::End);
                self.op(Op::Unreachable);
                self.op(Op::End);
                self.op(Op::LocalSet(self.locals[exception].start));
                labels.branch(self, unwind, false, 0);
            }
            T::Switch {
                domain,
                value,
                ref cases,
                otherwise,
                ..
            } => {
                let wide = domain.width() == lir::IntegerWidth::W64;
                let mask = domain.raw_bits(u64::MAX);
                for &(bits, dest) in cases {
                    self.value(value)?;
                    // Compare the original bits even for sign-extended parameters.
                    if mask < u64::from(u32::MAX) {
                        self.op(Op::I32Const(mask as i32));
                        self.op(Op::I32And);
                    }
                    if wide {
                        self.op(Op::I64Const(bits as i64));
                        self.op(Op::I64Eq);
                    } else {
                        self.op(Op::I32Const(bits as i32));
                        self.op(Op::I32Eq);
                    }
                    labels.branch(self, dest, true, 0);
                }
                labels.branch(self, otherwise, false, 0);
            }
            T::Unreachable => self.op(Op::Unreachable),
            ref other => {
                return Err(Error::InvalidBody(format!(
                    "invalid Wasm terminator {other:?}"
                )));
            }
        }
        Ok(())
    }
    pub(super) fn release_frame(&mut self, frame: u32) {
        self.code.push(Fragment::StackLoad);
        self.op(Op::I32Const(frame as i32));
        self.op(Op::I32Add);
        self.code.push(Fragment::StackStore);
    }
}
