use super::*;
use enc::{Encode, Instruction as Op};
use lir::{Instruction as I, LirType as Ty, Value};
use std::ops::Range;

mod control;
mod integer;
mod storage;

pub fn emit(cone: &lir::ConeLirOutput<ModuleInfo>) -> Result<Members, Error> {
    let module = cone.module();
    let info = &module.target;
    let mut output = Members {
        target: info.target.id,
        heap: Default::default(),
        functions: Default::default(),
    };
    for (_, ty) in info.heap.iter() {
        let fields = ty.fields.iter().map(|&ty| member_type(info, ty)).collect();
        if output.heap.insert(ty.exact, fields).is_some() {
            return Err(Error::ConflictingHeapType(ty.exact));
        }
    }
    for function in &module.functions {
        let body = function.execution.body;
        if output
            .functions
            .insert(body, Writer::emit(info, function)?)
            .is_some()
        {
            return Err(Error::DuplicateFunction(body));
        }
    }
    Ok(output)
}

fn member_type(info: &ModuleInfo, ty: Component) -> MemberType {
    match ty {
        Component::I32 => MemberType::I32,
        Component::I64 => MemberType::I64,
        Component::F32 => MemberType::F32,
        Component::F64 => MemberType::F64,
        Component::Ref(r) => MemberType::Ref(HeapRef {
            heap: info.heap[r.heap].exact,
            nullable: r.nullable,
        }),
    }
}

struct Writer<'a> {
    info: &'a ModuleInfo,
    function: &'a lir::Function<Execution>,
    code: Vec<Fragment>,
    parameters: Vec<Range<u32>>,
    locals: la_arena::ArenaMap<lir::LocalId, Range<u32>>,
    temps: la_arena::ArenaMap<lir::TempId, Range<u32>>,
    types: Vec<MemberType>,
    parameter_count: u32,
}

impl<'a> Writer<'a> {
    fn emit(
        info: &'a ModuleInfo,
        f: &'a lir::Function<Execution>,
    ) -> Result<FunctionMember, Error> {
        let mut writer = Self {
            info,
            function: f,
            code: vec![],
            parameters: vec![],
            locals: Default::default(),
            temps: Default::default(),
            types: vec![],
            parameter_count: 0,
        };
        writer.allocate()?;
        writer.control()?;
        writer.op(Op::End);

        let mut locals = writer.types.split_off(writer.parameter_count as usize);
        // A Wasm local needs a default. Reads restore its declared nullability.
        for ty in &mut locals {
            if let MemberType::Ref(r) = ty {
                r.nullable = true;
            }
        }
        Ok(FunctionMember {
            parameters: writer.types,
            results: f
                .execution
                .signature
                .result
                .components
                .iter()
                .map(|&ty| member_type(info, ty))
                .collect(),
            locals,
            code: writer.code,
        })
    }

    fn op(&mut self, op: Op<'_>) {
        if let Some(Fragment::Bytes(bytes)) = self.code.last_mut() {
            op.encode(bytes);
        } else {
            let mut bytes = Vec::new();
            op.encode(&mut bytes);
            self.code.push(Fragment::Bytes(bytes));
        }
    }

    fn instruction(&mut self, instruction: &I) -> Result<(), Error> {
        match *instruction {
            I::Wasm(ref operation) => self.operation(operation)?,
            I::Store { local, value } => self.store(local, value)?,
            I::CopyValue { out, value } => {
                self.value(value)?;
                self.save(out);
            }
            I::MakeZstValue { out, .. } => self.save(out),
            I::MakeAggregate { out, ref elements } => {
                for &element in elements {
                    self.value(element)?;
                }
                self.save(out);
            }
            I::LocalAddress { out, local } => {
                let (Place::Linear { offset, .. } | Place::AddressToken { offset }) =
                    self.place(local)?
                else {
                    return Err(Error::InvalidBody("address of a component local".into()));
                };
                self.op(Op::GlobalGet(0));
                self.op(Op::I32Const(*offset as i32));
                self.op(Op::I32Add);
                self.save(out);
            }
            I::RawLoad {
                out,
                pointer,
                ref pointee,
            } => {
                self.value(pointer)?;
                self.memory(pointee, 0, false)?;
                self.save(out);
            }
            I::RawStore {
                pointer,
                value,
                ref pointee,
            } => {
                self.value(pointer)?;
                self.value(value)?;
                self.memory(pointee, 0, true)?;
            }
            I::PtrOffset {
                out,
                pointer,
                element_offset,
                element_size,
                subtract,
            } => {
                self.value(pointer)?;
                self.value(element_offset)?;
                self.op(Op::I32WrapI64);
                self.op(Op::I32Const(element_size.get() as i32));
                self.op(Op::I32Mul);
                self.op(if subtract { Op::I32Sub } else { Op::I32Add });
                self.save(out);
            }
            I::ULongToPtr { out, value } => {
                self.value(value)?;
                self.op(Op::I32WrapI64);
                self.save(out);
            }
            I::PtrToULong { out, value } => {
                self.value(value)?;
                self.op(Op::I64ExtendI32U);
                self.save(out);
            }
            _ => self.scalar(instruction)?,
        }
        Ok(())
    }

    fn operation(&mut self, op: &Operation) -> Result<(), Error> {
        match *op {
            Operation::StructNew { out, heap } => {
                self.code
                    .push(Fragment::StructNew(self.info.heap[heap].exact));
                self.save(out);
            }
            Operation::StructGet { out, object, field } => {
                self.value(object)?;
                self.code.push(Fragment::StructGet(
                    self.info.heap[field.owner].exact,
                    field.index,
                ));
                self.save(out);
            }
            Operation::StructSet {
                object,
                field,
                value,
            } => {
                self.value(object)?;
                self.value(value)?;
                self.code.push(Fragment::StructSet(
                    self.info.heap[field.owner].exact,
                    field.index,
                ));
            }
            Operation::Call {
                out,
                target,
                ref arguments,
            } => {
                for &argument in arguments {
                    self.value(argument)?;
                }
                self.code.push(Fragment::Call(target));
                if let Some(out) = out {
                    self.save(out);
                }
            }
        }
        Ok(())
    }
}
