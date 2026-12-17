//! Array indices remain Long through the MIR bounds checks. Only physical
//! column accesses consume an i32 index. A ZST never needs that conversion.
use super::*;
use lir::{ArrayAction as A, ArrayAssemblyPart as Part};

impl Writer<'_> {
    pub(super) fn scratch(&mut self, ty: MemberType) -> Result<u32, Error> {
        let local = index(self.types.len())?;
        self.types.push(ty);
        Ok(local)
    }

    pub(super) fn owner(&self, value: Value) -> Result<HeapTypeId, Error> {
        let range = self
            .slots(value)
            .ok_or(Error::InvalidSignature("invalid array operand"))?;
        let MemberType::Ref(r) = self.types[range.start as usize] else {
            return Err(Error::InvalidSignature("expected array"));
        };
        self.info
            .heap
            .iter()
            .find_map(|(id, ty)| (TypeRef::from(ty.exact) == r.heap).then_some(id))
            .ok_or(Error::MissingHeapType(r.heap))
    }

    fn column_count(&self, id: HeapTypeId) -> Result<u32, Error> {
        index(
            self.info.heap[id]
                .columns
                .as_ref()
                .ok_or(Error::InvalidSignature("missing array columns"))?
                .len(),
        )
    }

    pub(super) fn length(&mut self, id: HeapTypeId, array: Value) -> Result<(), Error> {
        self.value(array)?;
        self.code
            .push(Fragment::StructGet(self.info.heap[id].exact.into(), 0));
        Ok(())
    }

    pub(super) fn guard(&mut self) {
        self.op(Op::If(enc::BlockType::Empty));
        self.op(Op::Unreachable);
        self.op(Op::End);
    }

    // Consume a Long count. All backing columns have the same element count.
    pub(super) fn new_array(&mut self, id: HeapTypeId, out: lir::TempId) -> Result<(), Error> {
        let length = self.scratch(MemberType::I64)?;
        self.op(Op::LocalTee(length));
        self.op(Op::I64Const(if self.column_count(id)? == 0 {
            i64::MAX
        } else {
            u32::MAX.into()
        }));
        self.op(Op::I64GtU);
        self.guard();
        self.code
            .push(Fragment::ArrayNew(self.info.heap[id].exact.into(), length));
        self.save(out);
        Ok(())
    }

    pub(super) fn column(
        &mut self,
        id: HeapTypeId,
        array: Value,
        column: u32,
    ) -> Result<(), Error> {
        self.value(array)?;
        self.code
            .push(Fragment::Column(self.info.heap[id].exact.into(), column));
        Ok(())
    }

    fn set(
        &mut self,
        id: HeapTypeId,
        array: Value,
        start: u32,
        value: Value,
        offset: impl Fn(&mut Self) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let slots = self.slots(value);
        let count = slots.as_ref().map_or(1, |r| r.len());
        let owner = self.info.heap[id].exact.into();
        for i in 0..index(count)? {
            let n = start.checked_add(i).ok_or(Error::IndexOverflow)?;
            self.column(id, array, n)?;
            offset(self)?;
            if let Some(range) = &slots {
                self.op(Op::LocalGet(range.start + i));
            } else {
                self.value(value)?;
            }
            self.code.push(Fragment::ArrayWrite(owner, n));
        }
        Ok(())
    }

    fn copy(
        &mut self,
        dst: (HeapTypeId, Value),
        src: (HeapTypeId, Value),
        offset: Option<u32>,
    ) -> Result<(), Error> {
        let (id, array) = dst;
        let (source, operand) = src;
        self.sync_array(source, operand, None, false)?;
        for n in 0..self.column_count(id)? {
            self.column(id, array, n)?;
            if let Some(cursor) = offset {
                self.op(Op::LocalGet(cursor));
                self.op(Op::I32WrapI64);
            } else {
                self.op(Op::I32Const(0));
            }
            self.column(source, operand, n)?;
            self.op(Op::I32Const(0));
            self.length(source, operand)?;
            self.op(Op::I32WrapI64);
            self.code
                .push(Fragment::ArrayCopy(self.info.heap[id].exact.into(), n));
        }
        Ok(())
    }

    fn part_len(&mut self, part: Part) -> Result<(), Error> {
        match part {
            Part::Element(_) => self.op(Op::I64Const(1)),
            Part::CopyArray(value) => self.length(self.owner(value)?, value)?,
        }
        Ok(())
    }

    fn assembly(&mut self, id: HeapTypeId, out: lir::TempId, parts: &[Part]) -> Result<(), Error> {
        let cursor = self.scratch(MemberType::I64)?;
        self.op(Op::I64Const(0));
        for &part in parts {
            self.part_len(part)?;
            self.op(Op::I64Add);
            self.op(Op::LocalTee(cursor));
            self.op(Op::I64Const(0));
            self.op(Op::I64LtS);
            self.guard();
            self.op(Op::LocalGet(cursor));
        }
        self.new_array(id, out)?;
        if self.column_count(id)? == 0 {
            return Ok(());
        }
        self.op(Op::I64Const(0));
        self.op(Op::LocalSet(cursor));
        let dst = Value::Temp(out);
        for &part in parts {
            match part {
                Part::CopyArray(src) => {
                    self.copy((id, dst), (self.owner(src)?, src), Some(cursor))?
                }
                Part::Element(value) => self.set(id, dst, 0, value, |w| {
                    w.op(Op::LocalGet(cursor));
                    w.op(Op::I32WrapI64);
                    Ok(())
                })?,
            }
            self.op(Op::LocalGet(cursor));
            self.part_len(part)?;
            self.op(Op::I64Add);
            self.op(Op::LocalSet(cursor));
        }
        Ok(())
    }

    pub(super) fn array(&mut self, id: HeapTypeId, action: &A<HeapTypeId>) -> Result<(), Error> {
        let owner = self.info.heap[id].exact.into();
        match *action {
            A::Len { out, operand } => {
                self.length(id, operand)?;
                self.save(out);
            }
            A::AllocDynamic { out, count } => {
                self.value(count)?;
                self.new_array(id, out)?;
            }
            A::Alloc { out, ref elements } => {
                self.op(Op::I64Const(index(elements.len())?.into()));
                self.new_array(id, out)?;
                for (i, &value) in elements.iter().enumerate() {
                    self.set(id, Value::Temp(out), 0, value, |w| {
                        w.op(Op::I32Const(index(i)? as i32));
                        Ok(())
                    })?;
                }
            }
            A::Get {
                out,
                array,
                index: at,
            } => {
                self.sync_array(id, array, Some(at), false)?;
                for n in 0..self.column_count(id)? {
                    self.column(id, array, n)?;
                    self.value(at)?;
                    self.op(Op::I32WrapI64);
                    self.code.push(Fragment::ArrayRead(owner, n));
                }
                self.save(out);
            }
            A::Set {
                array,
                index: at,
                field,
                value,
            } => {
                if field.is_some() {
                    self.sync_array(id, array, Some(at), false)?;
                }
                self.set(id, array, field.unwrap_or(0), value, |w| {
                    w.value(at)?;
                    w.op(Op::I32WrapI64);
                    Ok(())
                })?;
                self.sync_array(id, array, Some(at), true)?;
            }
            A::Clone {
                out,
                source_type,
                operand,
            } => {
                self.length(source_type, operand)?;
                self.new_array(id, out)?;
                self.copy((id, Value::Temp(out)), (source_type, operand), None)?;
            }
            A::Assembly { out, ref parts } => self.assembly(id, out, parts)?,
        }
        Ok(())
    }
}
