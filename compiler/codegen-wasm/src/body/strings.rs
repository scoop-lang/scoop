//! String and byte-array operations share the packed GC byte column.
//! Core establishes UTF-8 validity and range semantics before the copy.
use super::*;
use enc::BlockType::Empty;
use lir::{ByteCopySource as B, StringConcatPart as Part, StringCopySource as S, TempId};

impl Writer<'_> {
    fn heap_bytes(&mut self, id: HeapTypeId, array: Value) -> Result<(), Error> {
        self.column(id, array, 0)
    }

    fn offset(&mut self, value: Value) -> Result<(), Error> {
        self.value(value)?;
        self.op(Op::I32WrapI64);
        Ok(())
    }

    fn length32(&mut self, value: Value) -> Result<(), Error> {
        self.length(self.owner(value)?, value)?;
        self.op(Op::I32WrapI64);
        Ok(())
    }

    fn read_byte(&mut self, string: Value, offset: u32, extra: u32) -> Result<(), Error> {
        let id = self.owner(string)?;
        self.heap_bytes(id, string)?;
        self.op(Op::LocalGet(offset));
        if extra != 0 {
            self.op(Op::I32Const(extra as i32));
            self.op(Op::I32Add);
        }
        self.code
            .push(Fragment::ArrayRead(self.info.heap[id].exact.into(), 0));
        Ok(())
    }

    fn byte_index(&mut self, string: Value, idx: Value) -> Result<u32, Error> {
        self.value(idx)?;
        self.length(self.owner(string)?, string)?;
        self.op(Op::I64GeU);
        self.guard();
        let offset = self.scratch(MemberType::I32)?;
        self.offset(idx)?;
        self.op(Op::LocalSet(offset));
        Ok(offset)
    }

    pub(super) fn string_byte(
        &mut self,
        out: TempId,
        string: Value,
        idx: Value,
    ) -> Result<(), Error> {
        self.sync_array(self.owner(string)?, string, Some(idx), false)?;
        let offset = self.byte_index(string, idx)?;
        self.read_byte(string, offset, 0)?;
        self.save(out);
        Ok(())
    }

    pub(super) fn write_byte(
        &mut self,
        string: Value,
        idx: Value,
        value: Value,
    ) -> Result<(), Error> {
        let owner = self.owner(string)?;
        self.heap_bytes(owner, string)?;
        self.offset(idx)?;
        self.value(value)?;
        self.code
            .push(Fragment::ArrayWrite(self.info.heap[owner].exact.into(), 0));
        self.sync_array(owner, string, Some(idx), true)
    }

    pub(super) fn character(
        &mut self,
        out: TempId,
        string: Value,
        idx: Value,
    ) -> Result<(), Error> {
        let offset = self.byte_index(string, idx)?;
        let first = self.scratch(MemberType::I32)?;
        self.read_byte(string, offset, 0)?;
        self.op(Op::LocalTee(first));
        self.op(Op::I32Const(0xc0));
        self.op(Op::I32And);
        self.op(Op::I32Const(0x80));
        self.op(Op::I32Eq);
        self.guard();
        self.op(Op::Block(Empty));
        for (extra, mask, limit) in [
            (0, 0x7f, 0x80),
            (1, 0x1f, 0xe0),
            (2, 0xf, 0xf0),
            (3, 7, 0x100),
        ] {
            self.op(Op::LocalGet(first));
            self.op(Op::I32Const(limit));
            self.op(Op::I32LtU);
            self.op(Op::If(Empty));
            self.op(Op::LocalGet(first));
            self.op(Op::I32Const(mask));
            self.op(Op::I32And);
            for n in 1..=extra {
                self.op(Op::I32Const(6));
                self.op(Op::I32Shl);
                self.read_byte(string, offset, n)?;
                self.op(Op::I32Const(63));
                self.op(Op::I32And);
                self.op(Op::I32Or);
            }
            self.save(out);
            self.op(Op::Br(1));
            self.op(Op::End);
        }
        self.op(Op::End);
        Ok(())
    }

    pub(super) fn compare_strings(&mut self, out: TempId, a: Value, b: Value) -> Result<(), Error> {
        let pos = self.scratch(MemberType::I32)?;
        let left = self.scratch(MemberType::I32)?;
        let right = self.scratch(MemberType::I32)?;
        self.op(Op::I32Const(0));
        self.op(Op::LocalSet(pos));
        self.op(Op::Block(Empty));
        self.op(Op::Loop(Empty));
        for (s, local) in [(a, left), (b, right)] {
            self.length32(s)?;
            self.op(Op::LocalSet(local));
        }
        for len in [left, right] {
            self.op(Op::LocalGet(pos));
            self.op(Op::LocalGet(len));
            self.op(Op::I32Eq);
            self.op(Op::BrIf(1));
        }
        for (s, local) in [(a, left), (b, right)] {
            self.read_byte(s, pos, 0)?;
            self.op(Op::LocalTee(local));
        }
        self.op(Op::I32Ne);
        self.op(Op::BrIf(1));
        self.op(Op::LocalGet(pos));
        self.op(Op::I32Const(1));
        self.op(Op::I32Add);
        self.op(Op::LocalSet(pos));
        self.op(Op::Br(0));
        self.op(Op::End);
        self.op(Op::End);
        for comparison in [Op::I32GtU, Op::I32LtU] {
            self.op(Op::LocalGet(left));
            self.op(Op::LocalGet(right));
            self.op(comparison);
        }
        self.op(Op::I32Sub);
        self.op(Op::I64ExtendI32S);
        self.save(out);
        Ok(())
    }

    pub(super) fn concat(
        &mut self,
        out: TempId,
        id: HeapTypeId,
        parts: &[Part],
    ) -> Result<(), Error> {
        let owner = self.info.heap[id].exact.into();
        self.op(Op::I64Const(0));
        for part in parts {
            match part {
                Part::Value(value) => self.length(id, *value)?,
                Part::Literal(text) => self.op(Op::I64Const(index(text.len())?.into())),
            }
            self.op(Op::I64Add);
        }
        self.new_array(id, out)?;
        let pos = self.scratch(MemberType::I32)?;
        self.op(Op::I32Const(0));
        self.op(Op::LocalSet(pos));
        for part in parts {
            self.heap_bytes(id, Value::Temp(out))?;
            self.op(Op::LocalGet(pos));
            match part {
                Part::Value(value) => {
                    self.heap_bytes(id, *value)?;
                    self.op(Op::I32Const(0));
                    self.length32(*value)?;
                    self.code.push(Fragment::ArrayCopy(owner, 0));
                    self.length32(*value)?;
                }
                Part::Literal(text) => {
                    self.op(Op::I32Const(0));
                    self.op(Op::I32Const(index(text.len())? as i32));
                    self.code
                        .push(Fragment::LiteralCopy(owner, text.as_bytes().to_vec()));
                    self.op(Op::I32Const(index(text.len())? as i32));
                }
            }
            self.op(Op::LocalGet(pos));
            self.op(Op::I32Add);
            self.op(Op::LocalSet(pos));
        }
        Ok(())
    }

    pub(super) fn string_copy(
        &mut self,
        out: TempId,
        id: HeapTypeId,
        source: S<HeapTypeId>,
    ) -> Result<(), Error> {
        match source {
            S::Zeroed(len) | S::Utf8 { length: len, .. } | S::BytePrefix { length: len, .. } => {
                self.value(len)?
            }
            S::Slice { start, end, .. } => {
                self.value(end)?;
                self.value(start)?;
                self.op(Op::I64Sub);
            }
            S::String(value) => self.length(id, value)?,
            S::Bytes { array, array_type } => self.length(array_type, array)?,
        }
        self.new_array(id, out)?;
        let target = Value::Temp(out);
        let zero = Value::IntegerConst(lir::LirIntegerConstant::Signed64(0));
        let bytes = match source {
            S::Zeroed(_) => return Ok(()),
            S::Utf8 { pointer, length } => B::Raw { pointer, length },
            S::String(s) => B::String(s),
            S::Bytes { array, array_type } => {
                return self.copy_heap_bytes((id, target), zero, (array_type, array), None, None);
            }
            S::BytePrefix {
                array,
                array_type,
                length,
            } => B::Prefix {
                array,
                array_type,
                length,
            },
            S::Slice { string, start, .. } => {
                self.heap_bytes(id, target)?;
                self.op(Op::I32Const(0));
                self.heap_bytes(id, string)?;
                self.offset(start)?;
                self.length32(target)?;
                self.code
                    .push(Fragment::ArrayCopy(self.info.heap[id].exact.into(), 0));
                return Ok(());
            }
        };
        self.byte_copy(id, target, zero, bytes)
    }

    pub(super) fn byte_copy(
        &mut self,
        id: HeapTypeId,
        target: Value,
        start: Value,
        source: B<HeapTypeId>,
    ) -> Result<(), Error> {
        let (owner, array, from, length) = match source {
            B::Raw { pointer, length } => {
                self.sync_array(id, target, None, false)?;
                self.copy_from_linear(id, target, start, pointer, length)?;
                return self.sync_array(id, target, None, true);
            }
            B::Prefix {
                array,
                array_type,
                length,
            } => (array_type, array, None, Some(length)),
            B::Range {
                array,
                array_type,
                start,
                length,
                ..
            } => (array_type, array, Some(start), Some(length)),
            B::String(array) => (self.owner(array)?, array, None, None),
        };
        self.copy_heap_bytes((id, target), start, (owner, array), from, length)
    }

    fn copy_heap_bytes(
        &mut self,
        (id, target): (HeapTypeId, Value),
        start: Value,
        (owner, array): (HeapTypeId, Value),
        from: Option<Value>,
        length: Option<Value>,
    ) -> Result<(), Error> {
        self.sync_array(id, target, None, false)?;
        self.sync_array(owner, array, None, false)?;
        self.heap_bytes(id, target)?;
        self.offset(start)?;
        self.heap_bytes(owner, array)?;
        match from {
            Some(offset) => self.offset(offset)?,
            None => self.op(Op::I32Const(0)),
        }
        match length {
            Some(length) => self.offset(length)?,
            None => {
                self.length(owner, array)?;
                self.op(Op::I32WrapI64);
            }
        }
        self.code
            .push(Fragment::ArrayCopy(self.info.heap[id].exact.into(), 0));
        self.sync_array(id, target, None, true)
    }

    fn copy_from_linear(
        &mut self,
        id: HeapTypeId,
        target: Value,
        start: Value,
        pointer: Value,
        length: Value,
    ) -> Result<(), Error> {
        let pos = self.scratch(MemberType::I32)?;
        self.value(length)?;
        self.op(Op::I64Const(u32::MAX.into()));
        self.op(Op::I64GtU);
        self.guard();
        self.value(pointer)?;
        self.op(Op::I64ExtendI32U);
        self.value(length)?;
        self.op(Op::I64Add);
        self.op(Op::I64Const(1i64 << 32));
        self.op(Op::I64GtU);
        self.guard();
        self.op(Op::I32Const(0));
        self.op(Op::LocalSet(pos));
        self.op(Op::Block(Empty));
        self.op(Op::Loop(Empty));
        self.op(Op::LocalGet(pos));
        self.offset(length)?;
        self.op(Op::I32Eq);
        self.op(Op::BrIf(1));
        self.heap_bytes(id, target)?;
        self.offset(start)?;
        self.op(Op::LocalGet(pos));
        self.op(Op::I32Add);
        self.value(pointer)?;
        self.op(Op::LocalGet(pos));
        self.op(Op::I32Add);
        self.op(Op::I32Load8U(enc::MemArg {
            offset: 0,
            align: 0,
            target: enc::MemArgTarget::Memory(0),
            ordering: None,
        }));
        self.code
            .push(Fragment::ArrayWrite(self.info.heap[id].exact.into(), 0));
        self.op(Op::LocalGet(pos));
        self.op(Op::I32Const(1));
        self.op(Op::I32Add);
        self.op(Op::LocalSet(pos));
        self.op(Op::Br(0));
        self.op(Op::End);
        self.op(Op::End);
        Ok(())
    }
}
