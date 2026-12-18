//! Array indices remain Long through the MIR bounds checks. Only physical
//! column accesses consume an i32 index. A ZST never needs that conversion.
use super::*;
use lir::{ArrayAccess as A, ArrayAllocation as Alloc, ArrayAssemblyPart as Part};

impl Writer<'_> {
    pub(super) fn scratch(&mut self, ty: MemberType) -> Result<u32, Error> {
        let local = index(self.types.len())?;
        self.types.push(ty);
        Ok(local)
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

    pub(super) fn length(&mut self, array: Value) -> Result<(), Error> {
        let id = self.owner(array)?;
        self.value(array)?;
        self.code
            .push(Fragment::StructGet(self.info.heap[id].exact.into(), 0));
        Ok(())
    }

    pub(super) fn length32(&mut self, value: Value) -> Result<(), Error> {
        self.length(value)?;
        self.op(Op::I32WrapI64);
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
        let owner = self.info.heap[id].exact.into();
        self.write_components(
            value,
            start,
            |w, column| {
                w.column(id, array, column)?;
                offset(w)
            },
            |column| Fragment::ArrayWrite(owner, column),
        )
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
            self.length32(operand)?;
            self.code
                .push(Fragment::ArrayCopy(self.info.heap[id].exact.into(), n));
        }
        Ok(())
    }

    fn part_len(&mut self, part: Part) -> Result<(), Error> {
        match part {
            Part::Element(_) => self.op(Op::I64Const(1)),
            Part::CopyArray(value) => self.length(value)?,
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

    pub(super) fn array_access(
        &mut self,
        id: HeapTypeId,
        access: A<lir::wasm::ColumnStart>,
    ) -> Result<(), Error> {
        let owner = self.info.heap[id].exact.into();
        match access {
            A::Len { out, operand } => {
                self.length(operand)?;
                self.save(out);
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
                self.set(id, array, field.map_or(0, |start| start.0), value, |w| {
                    w.value(at)?;
                    w.op(Op::I32WrapI64);
                    Ok(())
                })?;
                self.sync_array(id, array, Some(at), true)?;
            }
        }
        Ok(())
    }

    pub(super) fn allocate_array(
        &mut self,
        id: HeapTypeId,
        out: lir::TempId,
        allocation: &Alloc<HeapTypeId>,
    ) -> Result<(), Error> {
        match *allocation {
            Alloc::Dynamic { count, .. } => {
                self.value(count)?;
                self.new_array(id, out)?;
            }
            Alloc::Literal { ref elements } => {
                self.op(Op::I64Const(index(elements.len())?.into()));
                self.new_array(id, out)?;
                for (i, &value) in elements.iter().enumerate() {
                    self.set(id, Value::Temp(out), 0, value, |w| {
                        w.op(Op::I32Const(index(i)? as i32));
                        Ok(())
                    })?;
                }
            }
            Alloc::Clone {
                source_type,
                operand,
            } => {
                self.length(operand)?;
                self.new_array(id, out)?;
                self.copy((id, Value::Temp(out)), (source_type, operand), None)?;
            }
            Alloc::Assembly { ref parts, .. } => self.assembly(id, out, parts)?,
        }
        Ok(())
    }
}
