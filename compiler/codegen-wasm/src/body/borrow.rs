//! An outer borrow reserves aligned scratch bytes above the static area.
//! A nested borrow observes the same pointer. Only its creator commits and
//! restores the bump pointer. Ordinary exits and EH cleanups share this path.
use super::*;
use enc::BlockType::Empty;

impl<'a> Writer<'a> {
    fn transfer(&self, owner: HeapTypeId) -> Result<&'a BorrowLayout, Error> {
        self.info.heap[owner]
            .borrow
            .as_ref()
            .ok_or(Error::InvalidSignature(
                "array element contains managed references",
            ))
    }

    fn active_address(&mut self, owner: HeapTypeId, object: Value) -> Result<(), Error> {
        self.value(object)?;
        self.code
            .push(Fragment::StructGet(self.info.heap[owner].exact.into(), 1));
        Ok(())
    }

    pub(super) fn begin_borrow(
        &mut self,
        owner: HeapTypeId,
        object: Value,
        out: lir::TempId,
    ) -> Result<(), Error> {
        let layout = &self.transfer(owner)?.element;
        let width = layout.geometry.size();
        let mask = layout.geometry.alignment().get() - 1;
        let start = self.scratch(MemberType::I32)?;
        let end = self.scratch(MemberType::I64)?;
        self.active_address(owner, object)?;
        self.op(Op::If(enc::BlockType::Result(enc::ValType::I32)));
        // Only the compiler's local state uses zero. The source pointer is nonzero.
        self.op(Op::I32Const(0));
        self.op(Op::Else);
        self.code.push(Fragment::ScratchGet);
        self.op(Op::I64ExtendI32U);
        self.op(Op::I64Const(mask as i64));
        self.op(Op::I64Add);
        self.op(Op::I64Const(!(mask as i64)));
        self.op(Op::I64And);
        self.op(Op::LocalTee(end));
        self.op(Op::I32WrapI64);
        self.op(Op::LocalSet(start));
        // Nonempty columns already bounded length to u32. ZST arrays have
        // arbitrary Long length and need only an address token.
        self.length(owner, object)?;
        self.op(Op::I64Const(width as i64));
        self.op(Op::I64Mul);
        self.op(Op::LocalGet(end));
        self.op(Op::I64Add);
        self.op(Op::LocalTee(end));
        self.op(Op::LocalGet(start));
        self.op(Op::I64ExtendI32U);
        self.op(Op::I64Eq);
        self.op(Op::I64ExtendI32U);
        self.op(Op::LocalGet(end));
        self.op(Op::I64Add);
        self.op(Op::LocalTee(end));
        self.op(Op::I64Const(u32::MAX.into()));
        self.op(Op::I64GtU);
        self.guard();
        self.grow_to(end)?;
        self.value(object)?;
        self.op(Op::LocalGet(start));
        self.code
            .push(Fragment::StructSet(self.info.heap[owner].exact.into(), 1));
        self.code.push(Fragment::ScratchGet);
        self.op(Op::LocalGet(end));
        self.op(Op::I32WrapI64);
        self.code.push(Fragment::ScratchSet);
        self.transfer_range(owner, object, start, true)?;
        self.op(Op::End);
        self.save(out);
        Ok(())
    }

    fn grow_to(&mut self, end: u32) -> Result<(), Error> {
        let pages = self.scratch(MemberType::I64)?;
        self.op(Op::LocalGet(end));
        self.op(Op::I64Const(65535));
        self.op(Op::I64Add);
        self.op(Op::I64Const(16));
        self.op(Op::I64ShrU);
        self.op(Op::LocalTee(pages));
        self.op(Op::I32WrapI64);
        self.op(Op::MemorySize(0));
        self.op(Op::I32GtU);
        self.op(Op::If(Empty));
        self.op(Op::LocalGet(pages));
        self.op(Op::I32WrapI64);
        self.op(Op::MemorySize(0));
        self.op(Op::I32Sub);
        self.op(Op::MemoryGrow(0));
        self.op(Op::I32Const(-1));
        self.op(Op::I32Eq);
        self.guard();
        self.op(Op::End);
        Ok(())
    }

    pub(super) fn end_borrow(
        &mut self,
        owner: HeapTypeId,
        object: Value,
        state: Value,
    ) -> Result<(), Error> {
        self.value(state)?;
        self.op(Op::If(Empty));
        if self.transfer(owner)?.mutable {
            let start = self.scratch(MemberType::I32)?;
            self.active_address(owner, object)?;
            self.op(Op::LocalSet(start));
            self.transfer_range(owner, object, start, false)?;
        }
        self.value(object)?;
        self.op(Op::I32Const(0));
        self.code
            .push(Fragment::StructSet(self.info.heap[owner].exact.into(), 1));
        self.value(state)?;
        self.code.push(Fragment::ScratchSet);
        self.op(Op::End);
        Ok(())
    }

    // Live linear storage is authoritative for mutable aliases. Single-element
    // operations synchronize only that element. Bulk copies snapshot both
    // ranges before modifying any column, including overlapping byte copies.
    pub(super) fn sync_array(
        &mut self,
        owner: HeapTypeId,
        object: Value,
        at: Option<Value>,
        to_memory: bool,
    ) -> Result<(), Error> {
        let Some(layout) = self.info.heap[owner].borrow.as_ref() else {
            return Ok(());
        };
        if !layout.mutable || layout.element.fields.is_empty() {
            return Ok(());
        }
        let start = self.scratch(MemberType::I32)?;
        self.active_address(owner, object)?;
        self.op(Op::LocalTee(start));
        self.op(Op::If(Empty));
        if let Some(at) = at {
            let i = self.scratch(MemberType::I32)?;
            self.value(at)?;
            self.op(Op::I32WrapI64);
            self.op(Op::LocalSet(i));
            self.transfer_element(owner, object, start, i, to_memory)?;
        } else {
            self.transfer_range(owner, object, start, to_memory)?;
        }
        self.op(Op::End);
        Ok(())
    }

    fn transfer_range(
        &mut self,
        owner: HeapTypeId,
        object: Value,
        start: u32,
        to_memory: bool,
    ) -> Result<(), Error> {
        if self.transfer(owner)?.element.fields.is_empty() {
            return Ok(());
        }
        let i = self.scratch(MemberType::I32)?;
        self.op(Op::I32Const(0));
        self.op(Op::LocalSet(i));
        self.op(Op::Block(Empty));
        self.op(Op::Loop(Empty));
        self.op(Op::LocalGet(i));
        self.length(owner, object)?;
        self.op(Op::I32WrapI64);
        self.op(Op::I32GeU);
        self.op(Op::BrIf(1));
        self.transfer_element(owner, object, start, i, to_memory)?;
        self.op(Op::LocalGet(i));
        self.op(Op::I32Const(1));
        self.op(Op::I32Add);
        self.op(Op::LocalSet(i));
        self.op(Op::Br(0));
        self.op(Op::End);
        self.op(Op::End);
        Ok(())
    }

    fn transfer_element(
        &mut self,
        owner: HeapTypeId,
        object: Value,
        start: u32,
        i: u32,
        to_memory: bool,
    ) -> Result<(), Error> {
        let element = &self.transfer(owner)?.element;
        let ty = self.info.heap[owner].exact.into();
        for (n, &field) in element.fields.iter().enumerate() {
            let n = index(n)?;
            if !to_memory {
                self.column(owner, object, n)?;
                self.op(Op::LocalGet(i));
            }
            self.op(Op::LocalGet(start));
            self.op(Op::LocalGet(i));
            self.op(Op::I32Const(element.geometry.size() as i32));
            self.op(Op::I32Mul);
            self.op(Op::I32Add);
            if to_memory {
                self.column(owner, object, n)?;
                self.op(Op::LocalGet(i));
                self.code.push(Fragment::ArrayRead(ty, n));
            }
            self.linear_field(field, 0, to_memory)?;
            if !to_memory {
                self.code.push(Fragment::ArrayWrite(ty, n));
            }
        }
        Ok(())
    }
}
