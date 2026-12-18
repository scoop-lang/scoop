use super::*;
use lir::PointerKind::{Code, Raw};

impl<'a> Writer<'a> {
    pub(super) fn allocate(&mut self) -> Result<(), Error> {
        let f = self.function;
        for arg in &f.execution.signature.parameters {
            let slot = self.components(&arg.components)?;
            self.parameters.push(slot);
        }
        self.parameter_count = index(self.types.len())?;
        for (id, _) in f.locals.iter() {
            if let Place::Components(parts) = self.place(id)? {
                let slot = self.components(parts)?;
                self.locals.insert(id, slot);
            }
        }
        for (id, temp) in f.temps.iter() {
            let start = index(self.types.len())?;
            let parts = components(self.info.target.layout, &temp.ty)
                .map_err(|message| Error::InvalidBody(message.into()))?;
            self.components(&parts)?;

            self.temps.insert(id, start..index(self.types.len())?);
        }
        Ok(())
    }

    fn components(&mut self, parts: &[Component]) -> Result<Range<u32>, Error> {
        let start = index(self.types.len())?;
        self.types
            .extend(parts.iter().map(|&ty| self.info.member_type(ty)));
        Ok(start..index(self.types.len())?)
    }

    pub(super) fn place(&self, id: lir::LocalId) -> Result<&'a Place, Error> {
        match self.function.locals[id].storage() {
            lir::LocalStorage::Wasm { place, .. } => Ok(place),
            _ => Err(Error::InvalidBody("native local in Wasm function".into())),
        }
    }

    pub(super) fn value(&mut self, value: Value) -> Result<(), Error> {
        match value {
            Value::Temp(id) => self.get(self.temps[id].clone()),
            Value::Param(i) => self.get(self.parameters[i as usize].clone()),
            Value::Local(id) => match self.place(id)? {
                Place::AddressToken { .. } => {}
                Place::Components(_) => self.get(self.locals[id].clone()),
                Place::Linear { offset, fields } => {
                    self.linear_base(id)?;
                    self.memory(fields, *offset, false)?;
                }
            },
            Value::ContextKeyCell(key) => self.code.push(Fragment::ContextKey(key.0.into())),
            Value::BoolConst(b) => self.op(Op::I32Const(b.into())),
            Value::NullPointer(Raw | Code) => self.op(Op::I32Const(0)),
            Value::IntegerConst(v) if v.kind().width() == lir::IntegerWidth::W64 => {
                self.op(Op::I64Const(v.raw_bits() as i64))
            }
            Value::IntegerConst(v) => self.op(Op::I32Const(v.raw_bits() as i32)),
            Value::MachineScalar(v) => self.op(Op::I64Const(v.raw_bits() as i64)),
            Value::FloatConst(lir::LirFloatConstant::F32(bits)) => {
                self.op(Op::F32Const(f32::from_bits(bits).into()))
            }
            Value::FloatConst(lir::LirFloatConstant::F64(bits)) => {
                self.op(Op::F64Const(f64::from_bits(bits).into()))
            }
            _ => {
                return Err(Error::InvalidBody(format!(
                    "invalid Wasm operand {value:?}"
                )));
            }
        }
        Ok(())
    }

    /// Read the bound heap type, without converting to member slots and
    /// searching the module for the corresponding nominal type.
    pub(super) fn owner(&self, value: Value) -> Result<HeapTypeId, Error> {
        let ty = match value {
            Value::Temp(id) => &self.function.temps[id].ty,
            Value::Local(id) => self.function.locals[id].ty(),
            Value::Param(i) => match self.function.execution.signature.parameters[i as usize]
                .components
                .as_slice()
            {
                [Component::Ref(r)] => return Ok(r.heap),
                _ => return Err(Error::InvalidSignature("expected a reference parameter")),
            },
            _ => return Err(Error::InvalidSignature("expected a heap operand")),
        };
        match ty {
            lir::LirType::EngineRef(r) => Ok(r.heap),
            _ => Err(Error::InvalidSignature("expected a reference")),
        }
    }

    /// Values have already been read at their evaluation point. A slot
    /// range can be empty, while only scalar immediates can bypass slots.
    pub(super) fn write_components(
        &mut self,
        value: Value,
        start: u32,
        mut address: impl FnMut(&mut Self, u32) -> Result<(), Error>,
        write: impl Fn(u32) -> Fragment,
    ) -> Result<(), Error> {
        if let Some(slots) = self.slots(value) {
            for (i, slot) in slots.enumerate() {
                let field = start.checked_add(index(i)?).ok_or(Error::IndexOverflow)?;
                address(self, field)?;
                self.op(Op::LocalGet(slot));
                self.code.push(write(field));
            }
        } else {
            if !matches!(
                value,
                Value::IntegerConst(_)
                    | Value::FloatConst(_)
                    | Value::BoolConst(_)
                    | Value::MachineScalar(_)
                    | Value::NullPointer(_)
                    | Value::ContextKeyCell(_)
            ) {
                return Err(Error::InvalidBody(
                    "expected a value snapshot for a component write".into(),
                ));
            }
            address(self, start)?;
            self.value(value)?;
            self.code.push(write(start));
        }
        Ok(())
    }

    pub(super) fn slots(&self, value: Value) -> Option<Range<u32>> {
        match value {
            Value::Temp(id) => Some(self.temps[id].clone()),
            Value::Param(i) => Some(self.parameters[i as usize].clone()),
            Value::Local(id) => self.locals.get(id).cloned(),
            _ => None,
        }
    }

    pub(super) fn is_ref(&self, value: Value) -> bool {
        self.slots(value).is_some_and(|range| {
            !range.is_empty() && matches!(self.types[range.start as usize], MemberType::Ref(_))
        })
    }

    pub(super) fn get(&mut self, range: Range<u32>) {
        for i in range {
            self.op(Op::LocalGet(i));
            if i >= self.parameter_count
                && matches!(
                    self.types[i as usize],
                    MemberType::Ref(HeapRef {
                        nullable: false,
                        ..
                    })
                )
            {
                self.op(Op::RefAsNonNull);
            }
        }
    }

    pub(super) fn save(&mut self, id: lir::TempId) {
        for i in self.temps[id].clone().rev() {
            self.op(Op::LocalSet(i));
        }
    }

    pub(super) fn store(&mut self, id: lir::LocalId, value: Value) -> Result<(), Error> {
        match self.place(id)? {
            Place::AddressToken { .. } => {}
            Place::Components(_) => {
                self.value(value)?;
                for i in self.locals[id].clone().rev() {
                    self.op(Op::LocalSet(i));
                }
            }
            Place::Linear { offset, fields } => {
                self.linear_base(id)?;
                self.value(value)?;
                self.memory(fields, *offset, true)?;
            }
        }
        Ok(())
    }

    pub(super) fn memory(
        &mut self,
        fields: &[LinearField],
        offset: u32,
        write: bool,
    ) -> Result<(), Error> {
        if let [field] = fields {
            return self.linear_field(*field, offset, write);
        }
        // The stack holds the address followed by all source components.
        // Snapshot the whole value before a possibly overlapping write.
        let base = self.scratch(MemberType::I32)?;
        let values = if write {
            let first = index(self.types.len())?;
            for field in fields {
                self.scratch(self.column_type(field.kind))?;
            }
            for i in (first..index(self.types.len())?).rev() {
                self.op(Op::LocalSet(i));
            }
            Some(first)
        } else {
            None
        };
        self.op(Op::LocalSet(base));
        for (i, &field) in fields.iter().enumerate() {
            self.op(Op::LocalGet(base));
            if let Some(first) = values {
                self.op(Op::LocalGet(first + index(i)?));
            }
            self.linear_field(field, offset, write)?;
        }
        Ok(())
    }

    pub(super) fn column_type(&self, kind: Column) -> MemberType {
        match kind {
            Column::Byte | Column::Short => MemberType::I32,
            Column::Value(c) => self.info.member_type(c),
        }
    }

    pub(super) fn linear_field(
        &mut self,
        field: LinearField,
        base: u32,
        write: bool,
    ) -> Result<(), Error> {
        let offset = base.checked_add(field.offset).ok_or(Error::IndexOverflow)?;
        if !field.width.is_power_of_two() {
            return self.partial_word(offset, field.width, write);
        }
        use Column::{Byte, Short, Value as V};
        use Component::{F32, F64, I32, I64, Ref};
        let kind = match field.width {
            1 => Byte,
            2 => Short,
            _ => field.kind,
        };
        let arg = enc::MemArg {
            offset: offset.into(),
            align: match kind {
                Byte => 0,
                Short => 1,
                V(I32 | F32) => 2,
                V(I64 | F64) => 3,
                V(Ref(_)) => return Err(Error::InvalidSignature("linear reference access")),
            },
            target: enc::MemArgTarget::Memory(0),
            ordering: None,
        };
        self.op(match (kind, write) {
            (Byte, false) => Op::I32Load8U(arg),
            (Byte, true) => Op::I32Store8(arg),
            (Short, false) => Op::I32Load16U(arg),
            (Short, true) => Op::I32Store16(arg),
            (V(I32), false) => Op::I32Load(arg),
            (V(I32), true) => Op::I32Store(arg),
            (V(I64), false) => Op::I64Load(arg),
            (V(I64), true) => Op::I64Store(arg),
            (V(F32), false) => Op::F32Load(arg),
            (V(F32), true) => Op::F32Store(arg),
            (V(F64), false) => Op::F64Load(arg),
            (V(F64), true) => Op::F64Store(arg),
            (V(Ref(_)), _) => unreachable!("checked scalar column"),
        });
        Ok(())
    }
}
