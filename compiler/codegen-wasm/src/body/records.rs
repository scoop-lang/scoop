//! A byte-preserving value uses little-endian 64-bit lanes. Projections
//! can cross a lane boundary in an unaligned C record. Packing is register
//! only, including floating-point payloads and overlapping replacements.
use super::*;
use enc::Instruction::*;

impl<'a> Writer<'a> {
    fn record(&self, out: lir::TempId) -> Result<&'a ByteRecord, Error> {
        match &self.function.temps[out].ty {
            lir::LirType::WasmRecord(layout) => Ok(layout),
            _ => Err(Error::InvalidSignature("expected a linear record")),
        }
    }

    pub(super) fn make_record(
        &mut self,
        out: lir::TempId,
        elements: &[Value],
    ) -> Result<(), Error> {
        let record = self.record(out)?;
        if elements.len() != record.fields.len() {
            return Err(Error::InvalidSignature("record arity"));
        }
        self.operation(&Operation::Zero { out })?;
        for (fields, &element) in record.fields.iter().zip(elements) {
            self.put(out, fields, element, false)?;
        }
        Ok(())
    }

    pub(super) fn replace_bytes(
        &mut self,
        out: lir::TempId,
        source: Value,
        field: u32,
        value: Value,
    ) -> Result<(), Error> {
        let fields = self
            .record(out)?
            .fields
            .get(field as usize)
            .ok_or(Error::InvalidSignature("record field index"))?;
        self.value(source)?;
        self.save(out);
        self.put(out, fields, value, true)
    }

    fn word(&mut self, slot: u32) {
        self.op(LocalGet(slot));
        if self.types[slot as usize] == MemberType::I32 {
            self.op(I64ExtendI32U);
        }
    }

    fn put(
        &mut self,
        out: lir::TempId,
        fields: &[LinearField],
        value: Value,
        replace: bool,
    ) -> Result<(), Error> {
        self.value(value)?;
        let base = self.temps[out].start;
        for field in fields.iter().rev() {
            let kind = self.info.member_type(field.kind.component());
            match kind {
                MemberType::F32 => {
                    self.op(I32ReinterpretF32);
                    self.op(I64ExtendI32U);
                }
                MemberType::F64 => self.op(I64ReinterpretF64),
                MemberType::I32 => self.op(I64ExtendI32U),
                MemberType::I64 => {}
                MemberType::Ref(_) => {
                    return Err(Error::InvalidSignature("reference in byte record"));
                }
            }
            let bits = self.scratch(MemberType::I64)?;
            self.op(LocalSet(bits));
            let mut offset = field.offset;
            let mut used = 0;
            while used < field.width {
                let slot = base + offset / 8;
                let shift = (offset % 8) as u8;
                let n = (field.width - used).min(8 - shift);
                let mask = u64::MAX >> (8 * (8 - n));
                self.word(slot);
                if replace {
                    self.op(I64Const(!(mask << (shift * 8)) as i64));
                    self.op(I64And);
                }
                self.op(LocalGet(bits));
                if used > 0 {
                    self.op(I64Const(i64::from(used) * 8));
                    self.op(I64ShrU);
                }
                if n < 8 {
                    self.op(I64Const(mask as i64));
                    self.op(I64And);
                }
                if shift > 0 {
                    self.op(I64Const(i64::from(shift) * 8));
                    self.op(I64Shl);
                }
                self.op(I64Or);
                if self.types[slot as usize] == MemberType::I32 {
                    self.op(I32WrapI64);
                }
                self.op(LocalSet(slot));
                offset += u32::from(n);
                used += n;
            }
        }
        Ok(())
    }

    pub(super) fn extract_bytes(
        &mut self,
        out: lir::TempId,
        value: Value,
        fields: &[LinearField],
    ) -> Result<(), Error> {
        let base = self
            .slots(value)
            .ok_or(Error::InvalidSignature(
                "record projection requires a snapshot",
            ))?
            .start;
        for field in fields {
            let slot = base + field.offset / 8;
            let shift = field.offset % 8 * 8;
            self.word(slot);
            if shift > 0 {
                self.op(I64Const(shift.into()));
                self.op(I64ShrU);
                if shift + u32::from(field.width) * 8 > 64 {
                    self.word(slot + 1);
                    self.op(I64Const((64 - shift).into()));
                    self.op(I64Shl);
                    self.op(I64Or);
                }
            }
            if field.width < 8 {
                self.op(I64Const((u64::MAX >> (8 * (8 - field.width))) as i64));
                self.op(I64And);
            }
            match self.info.member_type(field.kind.component()) {
                MemberType::F32 => {
                    self.op(I32WrapI64);
                    self.op(F32ReinterpretI32);
                }
                MemberType::F64 => self.op(F64ReinterpretI64),
                MemberType::I32 => self.op(I32WrapI64),
                MemberType::I64 => {}
                MemberType::Ref(_) => {
                    return Err(Error::InvalidSignature("reference in byte record"));
                }
            }
        }
        self.save(out);
        Ok(())
    }

    // A 3/5/6/7-byte tail may end exactly at the memory boundary. Never
    // widen its access to the natural width of the carrier.
    pub(super) fn partial_word(
        &mut self,
        offset: u32,
        width: u8,
        write: bool,
    ) -> Result<(), Error> {
        let base = self.scratch(MemberType::I32)?;
        let word = self.scratch(MemberType::I64)?;
        if write {
            if width < 4 {
                self.op(I64ExtendI32U);
            }
            self.op(LocalSet(word));
        }
        self.op(LocalSet(base));
        if !write {
            self.op(I64Const(0));
        }
        for i in 0..width {
            self.op(LocalGet(base));
            let arg = enc::MemArg {
                offset: u64::from(offset) + u64::from(i),
                align: 0,
                target: enc::MemArgTarget::Memory(0),
                ordering: None,
            };
            if write {
                self.op(LocalGet(word));
                self.op(I64Const(i64::from(i) * 8));
                self.op(I64ShrU);
                self.op(I64Store8(arg));
            } else {
                self.op(I64Load8U(arg));
                self.op(I64Const(i64::from(i) * 8));
                self.op(I64Shl);
                self.op(I64Or);
            }
        }
        if !write && width < 4 {
            self.op(I32WrapI64);
        }
        Ok(())
    }
}
