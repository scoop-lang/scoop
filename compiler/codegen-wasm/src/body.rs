use super::*;
use enc::{Encode, Instruction as Op};
use lir::{Instruction as I, Value};
use std::ops::Range;

mod arrays;
mod borrow;
mod context;
mod control;
mod floating;
mod frames;
mod integer;
mod records;
mod storage;
mod strings;

pub fn emit(cone: &lir::ConeLirOutput<ModuleInfo>) -> Result<Members, Error> {
    let module = cone.module();
    let info = &module.target;
    let mut interface = Interface {
        relations: info.relations.clone(),
        globals: info
            .globals
            .iter()
            .map(|(&id, (layout, _))| (id, layout.clone()))
            .collect(),
        entry: cone.exports().entry.map(|entry| Entry {
            main: entry.main.into(),
            arguments: entry.arguments.map(Into::into),
        }),
        eager: cone
            .exports()
            .eager
            .iter()
            .copied()
            .map(Into::into)
            .collect(),
        imports: info.imports.clone(),
        ..Default::default()
    };
    for (id, ty) in info.heap.iter().filter(|(_, ty)| !ty.imported) {
        let fields = ty.fields.iter().map(|&ty| info.member_type(ty)).collect();
        let layout = HeapLayout {
            diagnostic_name: ty.diagnostic_name.clone(),
            fields,
            columns: info.member_columns(id),
            base: ty.base.map(|id| info.heap[id].exact.into()),
            dispatch: ty.dispatch.clone(),
        };
        if interface.heap.insert(ty.exact.into(), layout).is_some() {
            return Err(Error::ConflictingHeapType(ty.exact.into()));
        }
    }
    for function in &module.functions {
        let body = function.execution.body;
        let identity = &info.identity[&body];
        let callable = Callable {
            source: identity.source.clone(),
            effect: function.gc_effect,
            abi: info.member_abi(&function.execution.signature),
        };
        let definition = Definition {
            linkage: identity.linkage,
            callable,
        };
        if interface
            .definitions
            .insert(body.into(), definition)
            .is_some()
        {
            return Err(Error::DuplicateFunction(body.into()));
        }
    }
    let mut code = Code {
        globals: info
            .globals
            .iter()
            .map(|(&id, (_, image))| (id, image.clone()))
            .collect(),
        constants: info.constants.clone(),
        ..Code::default()
    };
    for function in &module.functions {
        code.functions.insert(
            function.execution.body.into(),
            Writer::emit(info, function, &interface).map_err(|e| match e {
                Error::InvalidBody(reason) => {
                    Error::InvalidBody(format!("{}: {reason}", function.debug_name))
                }
                e => e,
            })?,
        );
    }
    Ok(Members {
        target: info.target.id,
        cone: module.cone,
        interface,
        code,
    })
}

struct Writer<'a> {
    interface: &'a Interface,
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
        interface: &'a Interface,
    ) -> Result<FunctionMember, Error> {
        let mut writer = Self {
            interface,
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
            I::StringByteLoad { out, string, index } => self.string_byte(out, string, index)?,
            I::StringByteStore {
                string,
                index,
                value,
            } => self.write_byte(string, index, value)?,
            I::TaskContextLoad { out } => {
                let id = self.owner(Value::Temp(out))?;
                self.code
                    .push(Fragment::TaskLoad(self.info.heap[id].exact.into()));
                self.save(out);
            }
            I::TaskContextStore { value } => {
                let id = self.owner(value)?;
                self.value(value)?;
                self.code
                    .push(Fragment::TaskStore(self.info.heap[id].exact.into()));
            }
            I::Wasm(ref operation) => self.operation(operation)?,
            I::Store { local, value } => self.store(local, value)?,
            I::CopyValue { out, value } => {
                self.value(value)?;
                self.save(out);
            }
            I::MakeZstValue { out, .. } => self.save(out),
            I::MakeAggregate { out, ref elements }
                if matches!(self.function.temps[out].ty, lir::LirType::WasmRecord(_)) =>
            {
                self.make_record(out, elements)?
            }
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
                self.linear_base(local)?;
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
            I::FloatBinary {
                out,
                kind,
                operation,
                lhs,
                rhs,
            } => {
                self.float_binary(kind, operation, lhs, rhs)?;
                self.save(out);
            }
            I::FloatUnary {
                out,
                kind,
                operation,
                operand,
            } => {
                self.float_unary(kind, operation, operand)?;
                self.save(out);
            }
            I::FloatConversion {
                out,
                conversion,
                operand,
            } => {
                self.float_conversion(conversion, operand)?;
                self.save(out);
            }
            _ => self.scalar(instruction)?,
        }
        Ok(())
    }

    fn operation(&mut self, op: &Operation) -> Result<(), Error> {
        match *op {
            Operation::StaticAddress { out, id }
            | Operation::StaticGet { out, id }
            | Operation::Enter { out, id }
            | Operation::Cycle { out, id } => {
                self.code.push(match op {
                    Operation::StaticAddress { .. } => Fragment::StaticAddress(id),
                    Operation::StaticGet { .. } => Fragment::StaticGet(id),
                    Operation::Enter { .. } => Fragment::Enter(id),
                    _ => Fragment::Cycle(id),
                });
                self.save(out);
            }
            Operation::StaticSet { value, id } => {
                self.value(value)?;
                self.code.push(Fragment::StaticSet(id));
            }
            Operation::Finish { id, failed } => self.code.push(Fragment::Finish(id, failed)),
            Operation::BeginBorrow { owner, object, out } => {
                self.begin_borrow(owner, object, out)?
            }
            Operation::EndBorrow {
                owner,
                object,
                state,
            } => self.end_borrow(owner, object, state)?,
            Operation::AllocationOverflow => self.op(Op::Unreachable),
            Operation::Host {
                out,
                import,
                ref arguments,
            } => {
                for &arg in arguments {
                    self.value(arg)?;
                }
                self.code.push(Fragment::Host(import));
                if import == HostImport::Exit {
                    self.op(Op::Unreachable);
                }
                if let Some(out) = out {
                    self.save(out);
                }
            }
            Operation::ForkTask { out, root, task } => {
                self.value(root)?;
                self.op(Op::RefIsNull);
                self.op(Op::If(enc::BlockType::Empty));
                self.operation(&Operation::Zero { out })?;
                self.op(Op::Else);
                self.operation(&Operation::StructNew { out, heap: task })?;
                self.operation(&Operation::StructSet {
                    object: Value::Temp(out),
                    field: Field {
                        owner: task,
                        index: 0,
                    },
                    value: root,
                })?;
                self.op(Op::End);
            }
            Operation::EnsureTask { out, current, task } => {
                self.value(current)?;
                self.op(Op::RefIsNull);
                self.op(Op::If(enc::BlockType::Empty));
                self.code
                    .push(Fragment::StructNew(self.info.heap[task].exact.into()));
                self.save(out);
                self.op(Op::Else);
                self.value(current)?;
                self.save(out);
                self.op(Op::End);
            }
            Operation::OptionalField { out, object, field } => {
                self.value(object)?;
                self.op(Op::RefIsNull);
                self.op(Op::If(enc::BlockType::Empty));
                self.operation(&Operation::Zero { out })?;
                self.op(Op::Else);
                self.operation(&Operation::StructGet { out, object, field })?;
                self.op(Op::End);
            }
            Operation::IsPresent { out, value } => {
                self.value(value)?;
                self.op(Op::RefIsNull);
                self.op(Op::I32Eqz);
                self.save(out);
            }
            Operation::Lookup {
                out,
                head,
                node,
                key,
            } => self.lookup(out, head, node, key.0.into())?,
            Operation::PrintTrace { object, owner } => {
                let owner = self.info.heap[owner].exact.into();
                self.value(object)?;
                self.code.push(Fragment::ClassIndex(owner));
                let local = self.scratch(MemberType::I32)?;
                self.op(Op::LocalSet(local));
                self.code.push(Fragment::PrintTrace { owner, local });
            }
            Operation::Concat {
                out,
                owner,
                ref parts,
            } => self.concat(out, owner, parts)?,
            Operation::Compare { out, a, b } => self.compare_strings(out, a, b)?,
            Operation::Character { out, string, index } => self.character(out, string, index)?,
            Operation::StringCopy { out, owner, source } => self.string_copy(out, owner, source)?,
            Operation::ByteCopy {
                source,
                target,
                start,
                owner,
            } => self.byte_copy(owner, target, start, source)?,
            Operation::Constant { out, id } => {
                self.code.push(Fragment::Constant(id));
                self.save(out);
            }
            Operation::Raise { exception, tag } => {
                self.value(exception)?;
                self.code
                    .push(Fragment::Throw(self.info.heap[tag].exact.into()));
            }
            Operation::Array { owner, ref action } => self.array(owner, action)?,
            Operation::Cast {
                out,
                object,
                target,
            } => {
                self.value(object)?;
                self.code
                    .push(Fragment::Cast(self.info.heap[target].exact.into()));
                self.save(out);
            }
            Operation::IsInstance {
                out,
                object,
                target,
            }
            | Operation::InterfaceTable {
                out,
                object,
                target,
            } => {
                let target = self.info.heap[target].exact.into();
                let range = self
                    .slots(object)
                    .ok_or_else(|| Error::InvalidBody("expected object reference".into()))?;
                let MemberType::Ref(r) = self.types[range.start as usize] else {
                    return Err(Error::InvalidBody("expected object type".into()));
                };
                self.value(object)?;
                self.code.push(Fragment::ClassIndex(r.heap));
                if matches!(op, Operation::IsInstance { .. }) {
                    let local = index(self.types.len())?;
                    self.types.push(MemberType::I32);
                    self.op(Op::LocalSet(local));
                    self.code.push(Fragment::Matches { target, local });
                } else {
                    self.code.push(Fragment::InterfaceTable(target));
                }
                self.save(out);
            }
            Operation::StructNew { out, heap } => {
                self.code
                    .push(Fragment::StructNew(self.info.heap[heap].exact.into()));
                self.save(out);
            }
            Operation::StructGet { out, object, field } => {
                for i in 0..self.temps[out].len() {
                    self.value(object)?;
                    self.code.push(Fragment::StructGet(
                        self.info.heap[field.owner].exact.into(),
                        field.index + index(i)?,
                    ));
                }
                self.save(out);
            }
            Operation::StructSet {
                object,
                field,
                value,
            } => {
                let owner = self.info.heap[field.owner].exact.into();
                if let Some(slots) = self.slots(value) {
                    for (i, slot) in slots.enumerate() {
                        self.value(object)?;
                        self.op(Op::LocalGet(slot));
                        self.code
                            .push(Fragment::StructSet(owner, field.index + index(i)?));
                    }
                } else {
                    self.value(object)?;
                    self.value(value)?;
                    self.code.push(Fragment::StructSet(owner, field.index));
                }
            }
            Operation::Zero { out } => {
                for i in self.temps[out].clone() {
                    self.op(match self.types[i as usize] {
                        MemberType::I32 => Op::I32Const(0),
                        MemberType::I64 => Op::I64Const(0),
                        MemberType::F32 => Op::F32Const(0.0f32.into()),
                        MemberType::F64 => Op::F64Const(0.0f64.into()),
                        MemberType::Ref(_) => Op::RefNull(enc::HeapType::Abstract {
                            shared: false,
                            ty: enc::AbstractHeapType::None,
                        }),
                    });
                }
                self.save(out);
            }
            Operation::ExtractBytes {
                out,
                value,
                ref fields,
            } => self.extract_bytes(out, value, fields)?,
            Operation::ReplaceBytes {
                out,
                source,
                field,
                value,
            } => self.replace_bytes(out, source, field, value)?,
            Operation::Project { out, value, start } => {
                if let Some(range) = self.slots(value) {
                    let count = index(self.temps[out].len())?;
                    if start
                        .checked_add(count)
                        .is_none_or(|n| n > range.end - range.start)
                    {
                        return Err(Error::InvalidBody(
                            "projection outside value components".into(),
                        ));
                    }
                    let begin = range.start + start;
                    self.get(begin..begin + count);
                } else if start == 0 && self.temps[out].len() == 1 {
                    self.value(value)?;
                } else {
                    return Err(Error::InvalidBody(
                        "component projection requires a value snapshot".into(),
                    ));
                }
                self.save(out);
            }
            Operation::NicheTag {
                out,
                value,
                payload,
            } => {
                let reference = self.is_ref(value);
                if let Some(range) = self.slots(value) {
                    self.op(Op::LocalGet(range.start));
                } else {
                    self.value(value)?;
                }
                self.op(if reference { Op::RefIsNull } else { Op::I32Eqz });
                if payload != 0 {
                    self.op(Op::I32Eqz);
                }
                self.op(Op::I64ExtendI32U);
                self.save(out);
            }
            Operation::IntegralTag {
                out,
                value,
                kind,
                ref variants,
            } => {
                let wide = kind.width() == lir::IntegerWidth::W64;
                self.op(Op::I64Const(-1));
                for (tag, &bits) in variants.iter().enumerate() {
                    self.op(Op::I64Const(tag as i64));
                    self.value(value)?;
                    if wide {
                        self.op(Op::I64Const(bits as i64));
                        self.op(Op::I64Ne);
                    } else {
                        self.convert(Conversion::integer(kind));
                        self.op(Op::I32Const(bits as i32));
                        self.convert(Conversion::integer(kind));
                        self.op(Op::I32Ne);
                    }
                    self.op(Op::Select);
                }
                self.save(out);
            }
            Operation::FunctionAddress { out, target } => {
                self.code.push(Fragment::FunctionAddress(target.into()));
                self.save(out);
            }
            Operation::Indirect {
                out,
                receiver,
                ref arguments,
                ref signature,
            } => {
                if arguments.len() != signature.parameters.len() {
                    return Err(Error::InvalidSignature("indirect call arity"));
                }
                for (&argument, plan) in arguments.iter().zip(&signature.parameters) {
                    self.value(argument)?;
                    self.convert(plan.conversion);
                }
                self.value(receiver)?;
                self.code.push(Fragment::Indirect(Box::new(
                    self.info.member_abi(signature),
                )));
                if let Some(out) = out {
                    self.save(out);
                }
            }
            Operation::Dispatch {
                out,
                view,
                slot,
                receiver,
                ref arguments,
                ref signature,
            } => {
                let range = self
                    .slots(receiver)
                    .ok_or_else(|| Error::InvalidBody("missing receiver".into()))?;
                let table = matches!(view, DispatchView::Interface(_));
                if range.len() != 1 + usize::from(table)
                    || arguments.len() + 1 != signature.parameters.len()
                {
                    return Err(Error::InvalidSignature("dynamic call arity"));
                }
                self.get(range.start..range.start + 1);
                for (&argument, plan) in arguments.iter().zip(&signature.parameters[1..]) {
                    self.value(argument)?;
                    self.convert(plan.conversion);
                }
                if table {
                    self.get(range.start + 1..range.end);
                } else {
                    let MemberType::Ref(r) = self.types[range.start as usize] else {
                        return Err(Error::InvalidSignature("expected reference receiver"));
                    };
                    self.get(range);
                    self.code.push(Fragment::ClassIndex(r.heap));
                }
                let view = view.map(|id| self.info.heap[id].exact.into());
                self.code.push(Fragment::Dispatch {
                    view,
                    slot,
                    signature: Box::new(self.info.member_abi(signature)),
                });
                if let Some(out) = out {
                    self.save(out);
                }
            }
            Operation::Call {
                out,
                target,
                ref arguments,
            } => {
                let key = BodyRef::from(target);
                let callable = self
                    .interface
                    .definitions
                    .get(&key)
                    .map(|d| &d.callable)
                    .or_else(|| self.interface.imports.get(&key))
                    .ok_or(Error::MissingFunction(key))?;
                if arguments.len() != callable.abi.parameters.len() {
                    return Err(Error::InvalidSignature("logical call arity"));
                }
                for (&value, plan) in arguments.iter().zip(&callable.abi.parameters) {
                    self.value(value)?;
                    self.convert(plan.conversion);
                }
                self.code.push(Fragment::Call(key));
                if let Some(out) = out {
                    self.save(out);
                }
            }
        }
        Ok(())
    }
}
