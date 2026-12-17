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
            let parts =
                components(&temp.ty).map_err(|message| Error::InvalidBody(message.into()))?;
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
                Place::Linear { offset, bytes } => {
                    self.op(Op::GlobalGet(0));
                    self.memory(bytes, *offset, false)?;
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
            Place::Linear { offset, bytes } => {
                self.op(Op::GlobalGet(0));
                self.value(value)?;
                self.memory(bytes, *offset, true)?;
            }
        }
        Ok(())
    }

    pub(super) fn memory(
        &mut self,
        bytes: &lir::ByteValue,
        offset: u32,
        write: bool,
    ) -> Result<(), Error> {
        let arg = enc::MemArg {
            offset: offset.into(),
            align: bytes
                .layout()
                .alignment()
                .get()
                .min(bytes.layout().size().get())
                .ilog2(),
            target: enc::MemArgTarget::Memory(0),
            ordering: None,
        };
        self.op(match (bytes.storage_type(), write) {
            (Ty::I1 | Ty::I8, false) => Op::I32Load8U(arg),
            (Ty::I1 | Ty::I8, true) => Op::I32Store8(arg),
            (Ty::I16, false) => Op::I32Load16U(arg),
            (Ty::I16, true) => Op::I32Store16(arg),
            (Ty::I32 | Ty::Ptr(Raw | Code), false) => Op::I32Load(arg),
            (Ty::I32 | Ty::Ptr(Raw | Code), true) => Op::I32Store(arg),
            (Ty::I64 | Ty::MachineScalar(_), false) => Op::I64Load(arg),
            (Ty::I64 | Ty::MachineScalar(_), true) => Op::I64Store(arg),
            (Ty::F32, false) => Op::F32Load(arg),
            (Ty::F32, true) => Op::F32Store(arg),
            (Ty::F64, false) => Op::F64Load(arg),
            (Ty::F64, true) => Op::F64Store(arg),
            _ => {
                return Err(Error::InvalidBody(format!(
                    "invalid linear payload {bytes:?}"
                )));
            }
        });
        Ok(())
    }
}
