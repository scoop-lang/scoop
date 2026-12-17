use super::*;
mod arrays;
mod constants;
mod dispatch;
mod hierarchy;
mod selection;
use selection::{Selected, select};

use enc::{Instruction as Op, ValType};
use std::collections::BTreeMap;

/// Resolve selected definitions in persistent identity order. A relocation
/// contributes its final LEB width to the newly encoded body and section.
pub fn assemble(objects: &[Members], entry: impl Into<BodyRef>) -> Result<Vec<u8>, Error> {
    let entry = entry.into();
    let Selected {
        heap,
        functions,
        mut dispatch,
        tag,
        constants,
    } = select(objects, entry)?;
    let main = &functions[&entry].0.callable.abi;
    if !main.parameters.is_empty() || main.result.components != [MemberType::I32] {
        return Err(Error::InvalidSignature(
            "scoop_main must take no arguments and return i32",
        ));
    }
    let order = hierarchy::order(&heap)?;
    let mut indices = Indices {
        columns: Default::default(),
        constants: constants
            .keys()
            .enumerate()
            .map(|(i, &id)| Ok((id, index(i + 1)?)))
            .collect::<Result<_, Error>>()?,
        heap: numbered(order.iter().copied())?,
        functions: numbered(functions.keys().copied())?,
    };

    let mut types = enc::TypeSection::new();
    let mut group = order
        .iter()
        .map(|id| indices.subtype(heap[id]))
        .collect::<Result<Vec<_>, Error>>()?;
    indices.arrays(&heap, &mut group)?;
    dispatch.types(&indices, &mut group)?;
    let function_base = index(group.len())?;
    if !group.is_empty() {
        types.ty().rec(group);
    }
    let mut declarations = enc::FunctionSection::new();
    let mut code = enc::CodeSection::new();
    let mut data = enc::DataSection::new();
    for (&id, &(definition, member)) in &functions {
        let abi = &definition.callable.abi;
        let (params, results) = indices.signature(abi)?;
        types.ty().function(params, results);
        declarations.function(
            function_base
                .checked_add(indices.functions[&id])
                .ok_or(Error::IndexOverflow)?,
        );
        let mut body = enc::Function::new_with_locals_types(indices.types(&member.locals)?);
        for part in &member.code {
            match part {
                Fragment::Constant(id) => indices.constant(&mut body, *id)?,
                Fragment::Throw(_) => body.instruction(&Op::Throw(0)),
                Fragment::Catch(ty) => {
                    let reference = enc::RefType {
                        heap_type: enc::HeapType::Concrete(indices.heap(*ty)?),
                        nullable: false,
                    };
                    body.instruction(&Op::Block(enc::BlockType::Result(ValType::Ref(reference))));
                    body.instruction(&Op::TryTable(
                        enc::BlockType::Empty,
                        vec![enc::Catch::One { tag: 0, label: 0 }].into(),
                    ))
                }
                Fragment::LiteralCopy(ty, bytes) => {
                    let segment = data.len();
                    data.passive(bytes.iter().copied());
                    let Some(&[(column, true)]) = indices.columns.get(ty).map(Vec::as_slice) else {
                        return Err(Error::ConflictingHeapType(*ty));
                    };
                    body.instruction(&Op::ArrayInitData {
                        array_type_index: column,
                        array_data_index: segment,
                    })
                }
                Fragment::Bytes(bytes) => body.raw(bytes.iter().copied()),
                Fragment::ArrayNew(id, count) => {
                    indices.array_new(&mut body, *id, *count, heap[id])?
                }
                Fragment::Column(id, column) => {
                    indices.column(&mut body, *id, *column, heap[id])?
                }
                Fragment::ArrayRead(id, n)
                | Fragment::ArrayWrite(id, n)
                | Fragment::ArrayCopy(id, n) => indices.access(&mut body, *id, *n, part)?,
                Fragment::StructNew(id) => indices.construct(&mut body, *id, heap[id])?,
                Fragment::ClassIndex(id) => body.instruction(&Op::StructGet {
                    struct_type_index: indices.heap(*id)?,
                    field_index: 0,
                }),
                Fragment::InterfaceTable(id) => dispatch.lookup(&mut body, *id),
                Fragment::Dispatch { view, slot, .. } => dispatch.call(&mut body, *view, *slot),
                Fragment::Cast(id) => body.instruction(&Op::RefCastNonNull(
                    enc::HeapType::Concrete(indices.heap(*id)?),
                )),
                Fragment::Matches { target, local } => {
                    indices.matches(&mut body, &heap, *target, *local)?
                }
                Fragment::StructGet(id, field) => body.instruction(&Op::StructGet {
                    struct_type_index: indices.heap(*id)?,
                    field_index: field.checked_add(1).ok_or(Error::IndexOverflow)?,
                }),
                Fragment::StructSet(id, field) => body.instruction(&Op::StructSet {
                    struct_type_index: indices.heap(*id)?,
                    field_index: field.checked_add(1).ok_or(Error::IndexOverflow)?,
                }),
                Fragment::Call(id) => body.instruction(&Op::Call(
                    *indices
                        .functions
                        .get(id)
                        .ok_or(Error::MissingFunction(*id))?,
                )),
            };
        }
        code.function(&body);
    }

    let (tables, elements) =
        dispatch.populate(&indices, &heap, &functions, &mut declarations, &mut code)?;
    let mut memory = enc::MemorySection::new();
    memory.memory(enc::MemoryType {
        minimum: 1,
        maximum: None,
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    let mut tags = enc::TagSection::new();
    if let Some(tag) = tag {
        let func_type_idx = function_base
            .checked_add(index(functions.len())?)
            .ok_or(Error::IndexOverflow)?;
        let ty = indices.ty(MemberType::Ref(HeapRef {
            heap: tag,
            nullable: false,
        }))?;
        types.ty().function([ty], []);
        tags.tag(enc::TagType {
            kind: enc::TagKind::Exception,
            func_type_idx,
        });
    }
    let mut globals = enc::GlobalSection::new();
    globals.global(
        enc::GlobalType {
            val_type: ValType::I32,
            mutable: true,
            shared: false,
        },
        &enc::ConstExpr::i32_const(1 << 16),
    );

    let start = if !constants.is_empty() {
        let function_index = declarations.len();
        let ty = function_base
            .checked_add(index(functions.len())?)
            .and_then(|n| n.checked_add(u32::from(tag.is_some())))
            .ok_or(Error::IndexOverflow)?;
        types.ty().function([], []);
        declarations.function(ty);
        let init = indices.initialize_constants(&constants, &heap, &mut globals, &mut data)?;
        code.function(&init);
        Some(enc::StartSection { function_index })
    } else {
        None
    };
    let mut exports = enc::ExportSection::new();
    exports.export("memory", enc::ExportKind::Memory, 0);
    exports.export(
        "scoop_main",
        enc::ExportKind::Func,
        indices.functions[&entry],
    );

    let mut module = enc::Module::new();
    module
        .section(&types)
        .section(&declarations)
        .section(&tables)
        .section(&memory)
        .section(&tags)
        .section(&globals)
        .section(&exports);
    if let Some(start) = start {
        module.section(&start);
    }
    module.section(&elements);
    if !data.is_empty() {
        module.section(&enc::DataCountSection { count: data.len() });
    }
    module.section(&code);
    if !data.is_empty() {
        module.section(&data);
    }
    Ok(module.finish())
}

fn numbered<K: Ord>(keys: impl Iterator<Item = K>) -> Result<BTreeMap<K, u32>, Error> {
    keys.enumerate().map(|(i, k)| Ok((k, index(i)?))).collect()
}

struct Indices {
    constants: BTreeMap<ConstantRef, u32>,
    columns: BTreeMap<TypeRef, Vec<(u32, bool)>>,
    heap: BTreeMap<TypeRef, u32>,
    functions: BTreeMap<BodyRef, u32>,
}

impl Indices {
    fn signature(&self, abi: &CallAbi<TypeRef>) -> Result<(Vec<ValType>, Vec<ValType>), Error> {
        let parameters = abi
            .parameters
            .iter()
            .flat_map(|v| &v.components)
            .map(|&ty| self.ty(ty))
            .collect::<Result<_, _>>()?;
        Ok((parameters, self.types(&abi.result.components)?))
    }

    fn heap(&self, id: TypeRef) -> Result<u32, Error> {
        self.heap
            .get(&id)
            .copied()
            .ok_or(Error::MissingHeapType(id))
    }

    fn types(&self, types: &[MemberType]) -> Result<Vec<ValType>, Error> {
        types.iter().map(|&ty| self.ty(ty)).collect()
    }

    fn ty(&self, ty: MemberType) -> Result<ValType, Error> {
        Ok(match ty {
            MemberType::I32 => ValType::I32,
            MemberType::I64 => ValType::I64,
            MemberType::F32 => ValType::F32,
            MemberType::F64 => ValType::F64,
            MemberType::Ref(reference) => ValType::Ref(enc::RefType {
                nullable: reference.nullable,
                heap_type: enc::HeapType::Concrete(self.heap(reference.heap)?),
            }),
        })
    }
}
