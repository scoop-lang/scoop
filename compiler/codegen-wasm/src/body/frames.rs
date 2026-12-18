//! Stable addresses are owned by a coroutine activation. The driver runs
//! many times but only terminal success or an escaping exception frees them.
use super::*;
use enc::BlockType::Empty;

impl Writer<'_> {
    pub(super) fn linear_base(&mut self, id: lir::LocalId) -> Result<(), Error> {
        match self.function.locals[id].lifetime() {
            lir::LocalPlaceLifetime::FunctionActivation => self.code.push(Fragment::StackAddress),
            lir::LocalPlaceLifetime::CoroutineFrame { parameter, .. } => {
                let frame = self
                    .function
                    .execution
                    .stable
                    .ok_or(Error::InvalidSignature("missing stable frame"))?;
                self.op(Op::LocalGet(self.parameters[parameter as usize].start));
                self.code.push(Fragment::StructGet(
                    self.info.heap[frame.base.owner].exact.into(),
                    frame.base.index,
                ));
            }
        }
        Ok(())
    }

    pub(super) fn enter_stable(&mut self, frame: StableFrame) {
        let id = self.info.heap[frame.base.owner].exact.into();
        let field = frame.base.index;
        self.op(Op::LocalGet(0));
        self.code.push(Fragment::StructGet(id, field));
        self.op(Op::I32Eqz);
        self.op(Op::If(Empty));
        self.op(Op::LocalGet(0));
        self.op(Op::I64Const(frame.size.into()));
        self.code.push(Fragment::ReserveLinear);
        self.code.push(Fragment::StructSet(id, field));
        self.op(Op::End);
    }

    pub(super) fn complete_step(&mut self, frame: StableFrame, value: Value) -> Result<(), Error> {
        let first = self
            .slots(value)
            .and_then(|range| range.into_iter().next())
            .ok_or(Error::InvalidSignature(
                "coroutine step must have a discriminant",
            ))?;
        self.op(Op::LocalGet(first));
        match frame.completion {
            StepCompletion::Tag(tag) => {
                self.op(Op::I64Const(tag.into()));
                self.op(Op::I64Eq);
            }
            StepCompletion::NonNull => {
                self.op(Op::RefIsNull);
                self.op(Op::I32Eqz);
            }
            StepCompletion::NonZero => {}
        }
        self.op(Op::If(Empty));
        self.release_stable(frame);
        self.op(Op::End);
        Ok(())
    }

    pub(super) fn release_stable(&mut self, frame: StableFrame) {
        let id = self.info.heap[frame.base.owner].exact.into();
        let field = frame.base.index;
        self.op(Op::LocalGet(0));
        self.code.push(Fragment::StructGet(id, field));
        self.code.push(Fragment::ReleaseLinear);
        self.op(Op::LocalGet(0));
        self.op(Op::I32Const(0));
        self.code.push(Fragment::StructSet(id, field));
    }
}
