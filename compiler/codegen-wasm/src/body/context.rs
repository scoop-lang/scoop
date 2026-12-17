use super::*;

impl Writer<'_> {
    pub(super) fn lookup(
        &mut self,
        out: lir::TempId,
        head: Value,
        node: HeapTypeId,
        key: TypeRef,
    ) -> Result<(), Error> {
        let ty = TypeRef::from(self.info.heap[node].exact);
        let cursor = self.scratch(MemberType::Ref(HeapRef {
            heap: ty,
            nullable: true,
        }))?;
        self.value(head)?;
        self.op(Op::LocalSet(cursor));
        self.operation(&Operation::Zero { out })?;
        self.op(Op::Block(enc::BlockType::Empty));
        self.op(Op::Loop(enc::BlockType::Empty));
        self.op(Op::LocalGet(cursor));
        self.op(Op::RefIsNull);
        self.op(Op::BrIf(1));
        self.op(Op::LocalGet(cursor));
        self.code.push(Fragment::StructGet(ty, 1));
        self.code.push(Fragment::ContextKey(key));
        self.op(Op::I32Eq);
        self.op(Op::If(enc::BlockType::Empty));
        self.op(Op::LocalGet(cursor));
        self.code.push(Fragment::StructGet(ty, 2));
        self.save(out);
        self.op(Op::Br(2));
        self.op(Op::End);
        self.op(Op::LocalGet(cursor));
        self.code.push(Fragment::StructGet(ty, 0));
        self.op(Op::LocalSet(cursor));
        self.op(Op::Br(0));
        self.op(Op::End);
        self.op(Op::End);
        Ok(())
    }
}
