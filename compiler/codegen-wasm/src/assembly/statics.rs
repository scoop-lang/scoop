//! Mutable GC globals hold real references. Initialization state and the
//! diagnostic name stack belong to this module instance, including on reentry.
use super::*;
use enc::ConstExpr as Expr;

struct Unit {
    state: u32,
    name: u32,
    length: u32,
}
enum Location {
    Linear(u32),
    Globals {
        fields: std::ops::Range<u32>,
        unit: Option<Unit>,
    },
}
pub(super) struct Statics {
    locations: BTreeMap<StaticRef, Location>,
    cursor: u32,
    base: linear::Base,
    pub needs_init: bool,
}

fn global(globals: &mut enc::GlobalSection, val_type: ValType, init: Expr) -> u32 {
    let id = globals.len();
    globals.global(
        enc::GlobalType {
            val_type,
            mutable: true,
            shared: false,
        },
        &init,
    );
    id
}

impl Statics {
    pub fn emit(
        indices: &Indices,
        storages: BTreeMap<StaticRef, (&StaticLayout, &StaticImage)>,
        globals: &mut enc::GlobalSection,
        init: &mut enc::Function,
        memory: &mut host::Diagnostics,
        data: &mut enc::DataSection,
    ) -> Result<Self, Error> {
        let mut locations = BTreeMap::new();
        let mut needs_init = false;
        let mut stack_size = 0u32;
        let mut longest = 0;
        for (id, (layout, image)) in storages {
            let (types, values, unit) = match (&layout.storage, image) {
                (StaticStorage::Linear { size, alignment }, StaticImage::Linear(bytes)) => {
                    let alignment = *alignment;
                    if !alignment.is_power_of_two() || index(bytes.len())? != *size {
                        return Err(Error::InvalidGlobal(id));
                    }
                    let padding = memory.reserve(0)?.wrapping_neg() & (alignment - 1);
                    memory.reserve(padding)?;
                    let address = memory.reserve((*size).max(1))?;
                    memory.alignment = memory.alignment.max(alignment);
                    memory.bytes_at(data, address, bytes.iter().copied())?;
                    locations.insert(id, Location::Linear(address));
                    continue;
                }
                (StaticStorage::Globals(types), StaticImage::Globals { values, unit }) => {
                    (types, values, unit)
                }
                _ => return Err(Error::InvalidGlobal(id)),
            };
            let start = memory.base.global(globals.len())?;
            if !values.is_empty() && values.len() != types.len() {
                return Err(Error::InvalidGlobal(id));
            }
            for (i, &ty) in types.iter().enumerate() {
                let initial = values.get(i).unwrap_or(&StaticValue::Bits(0));
                let bits = match *initial {
                    StaticValue::Bits(bits) => bits,
                    StaticValue::Constant(key) => {
                        if !matches!(ty, MemberType::Ref(_)) {
                            return Err(Error::InvalidGlobal(id));
                        }
                        indices
                            .constant(init, key)?
                            .instruction(&Op::GlobalSet(memory.base.global(globals.len())?));
                        needs_init = true;
                        0
                    }
                };
                let (ty, initial) = match indices.ty(ty)? {
                    ValType::I32 => (ValType::I32, Expr::i32_const(bits as i32)),
                    ValType::I64 => (ValType::I64, Expr::i64_const(bits as i64)),
                    ValType::F32 => (
                        ValType::F32,
                        Expr::f32_const(f32::from_bits(bits as u32).into()),
                    ),
                    ValType::F64 => (ValType::F64, Expr::f64_const(f64::from_bits(bits).into())),
                    ValType::Ref(mut r) if bits == 0 => {
                        r.nullable = true;
                        (ValType::Ref(r), Expr::ref_null(r.heap_type))
                    }
                    _ => return Err(Error::InvalidGlobal(id)),
                };
                global(globals, ty, initial);
            }
            let fields = start..memory.base.global(globals.len())?;
            let unit = if let Some(path) = unit {
                let text = format!("{path} -> ");
                let length = index(text.len())?;
                longest = longest.max(length);
                stack_size = stack_size.checked_add(length).ok_or(Error::IndexOverflow)?;
                let name = memory.reserve(length)?;
                memory.bytes_at(data, name, text.bytes())?;
                let state =
                    memory
                        .base
                        .global(global(globals, ValType::I32, Expr::i32_const(0)))?;
                Some(Unit {
                    state,
                    name,
                    length,
                })
            } else {
                None
            };
            locations.insert(id, Location::Globals { fields, unit });
        }
        // A unit enters the active chain at most once. A cycle appends the
        // repeated name in scratch space without changing the current chain.
        let cursor = if stack_size != 0 {
            let base = memory.reserve(
                stack_size
                    .checked_add(longest)
                    .ok_or(Error::IndexOverflow)?,
            )?;
            memory
                .base
                .global(global(globals, ValType::I32, Expr::i32_const(base as i32)))?
        } else {
            0
        };
        Ok(Self {
            locations,
            base: memory.base,
            cursor,
            needs_init,
        })
    }

    pub fn access<'a>(
        &self,
        body: &'a mut enc::Function,
        id: StaticRef,
        part: &Fragment,
    ) -> Result<&'a mut enc::Function, Error> {
        use lir::InitializationOutcome as Outcome;
        let outcome = |x| lir::MachineScalarValue::InitializationOutcome(x).raw_bits() as i32;
        let (fields, unit) = match (&self.locations[&id], part) {
            (Location::Linear(address), Fragment::StaticAddress(_)) => {
                return Ok(self.base.address(body, *address));
            }
            (Location::Linear(_), _) | (_, Fragment::StaticAddress(_)) => {
                return Err(Error::InvalidGlobal(id));
            }
            (Location::Globals { fields, unit }, _) => (fields, unit),
        };
        match part {
            Fragment::StaticGet(_) => {
                for n in fields.clone() {
                    body.instruction(&Op::GlobalGet(n));
                }
                return Ok(body);
            }
            Fragment::StaticSet(_) => {
                for n in fields.clone().rev() {
                    body.instruction(&Op::GlobalSet(n));
                }
                return Ok(body);
            }
            _ => {}
        }
        let unit = unit.as_ref().ok_or(Error::InvalidGlobal(id))?;
        let state = unit.state;
        let append = |body: &mut enc::Function, length: u32| {
            self.base
                .absolute(body.instruction(&Op::GlobalGet(self.cursor)));
            self.base
                .address(body, unit.name)
                .instruction(&Op::I32Const(length as i32))
                .instruction(&Op::MemoryCopy {
                    src_mem: 0,
                    dst_mem: 0,
                });
        };
        // Final states use the MIR outcome codes. A running unit stores the
        // start address of its active name, always above the first page.
        match *part {
            Fragment::Enter(_) => {
                body.instruction(&Op::GlobalGet(state))
                    .instruction(&Op::I32Eqz)
                    .instruction(&Op::If(enc::BlockType::Result(ValType::I32)));
                append(body, unit.length);
                body.instruction(&Op::GlobalGet(self.cursor))
                    .instruction(&Op::GlobalSet(state))
                    .instruction(&Op::GlobalGet(self.cursor))
                    .instruction(&Op::I32Const(unit.length as i32))
                    .instruction(&Op::I32Add)
                    .instruction(&Op::GlobalSet(self.cursor))
                    .instruction(&Op::I32Const(outcome(Outcome::RunInitializer)))
                    .instruction(&Op::Else)
                    .instruction(&Op::GlobalGet(state))
                    .instruction(&Op::I32Const(outcome(Outcome::Cycle)))
                    .instruction(&Op::GlobalGet(state))
                    .instruction(&Op::I32Const(65536))
                    .instruction(&Op::I32LtU)
                    .instruction(&Op::Select)
                    .instruction(&Op::End)
                    .instruction(&Op::I64ExtendI32U);
            }
            Fragment::Finish(_, failed) => {
                let done = if failed {
                    Outcome::Failed
                } else {
                    Outcome::Ready
                };
                body.instruction(&Op::GlobalGet(state))
                    .instruction(&Op::GlobalSet(self.cursor))
                    .instruction(&Op::I32Const(outcome(done)))
                    .instruction(&Op::GlobalSet(state));
            }
            Fragment::Cycle(_) => {
                let length = unit.length - 4;
                append(body, length);
                self.base.absolute(body.instruction(&Op::GlobalGet(state)));
                body.instruction(&Op::GlobalGet(self.cursor))
                    .instruction(&Op::I32Const(length as i32))
                    .instruction(&Op::I32Add)
                    .instruction(&Op::GlobalGet(state))
                    .instruction(&Op::I32Sub)
                    .instruction(&Op::I64ExtendI32U);
            }
            _ => unreachable!("initialization fragment"),
        }
        Ok(body)
    }
}
