use super::*;

use enc::{Instruction as Op, ValType};
use std::collections::BTreeMap;

/// Resolve selected definitions in persistent identity order. A relocation
/// contributes its final LEB width to the newly encoded body and section.
pub fn assemble(objects: &[Members]) -> Result<Vec<u8>, Error> {
    let mut heap = BTreeMap::new();
    let mut functions = BTreeMap::new();
    let mut entry = None;
    for object in objects {
        if object.target != objects[0].target {
            return Err(Error::TargetMismatch);
        }
        for (&exact, fields) in &object.heap {
            if let Some(previous) = heap.insert(exact, fields)
                && previous != fields
            {
                return Err(Error::ConflictingHeapType(exact));
            }
        }
        for (&body, member) in &object.functions {
            if functions.insert(body, member).is_some() {
                return Err(Error::DuplicateFunction(body));
            }
        }
        if let Some(body) = object.entry
            && entry.replace(body).is_some()
        {
            return Err(Error::DuplicateEntry);
        }
    }
    let entry = entry.ok_or(Error::MissingEntry)?;
    let main = functions.get(&entry).ok_or(Error::MissingFunction(entry))?;
    if !main.parameters.is_empty() || main.results != [MemberType::I32] {
        return Err(Error::InvalidSignature(
            "scoop_main must take no arguments and return i32",
        ));
    }
    let indices = Indices {
        heap: numbered(heap.keys().copied())?,
        functions: numbered(functions.keys().copied())?,
    };

    let mut types = enc::TypeSection::new();
    if !heap.is_empty() {
        let group = heap
            .values()
            .map(|fields| {
                let fields = fields
                    .iter()
                    .map(|&ty| {
                        Ok(enc::FieldType {
                            element_type: enc::StorageType::Val(indices.ty(ty)?),
                            mutable: true,
                        })
                    })
                    .collect::<Result<Vec<_>, Error>>()?;
                Ok(enc::SubType {
                    is_final: true,
                    supertype_idxs: Vec::new(),
                    composite_type: enc::CompositeType {
                        inner: enc::CompositeInnerType::Struct(enc::StructType {
                            fields: fields.into_boxed_slice(),
                        }),
                        shared: false,
                        descriptor: None,
                        describes: None,
                    },
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        types.ty().rec(group);
    }
    let mut declarations = enc::FunctionSection::new();
    let mut code = enc::CodeSection::new();
    let function_base = index(heap.len())?;
    for (&id, member) in &functions {
        types.ty().function(
            indices.types(&member.parameters)?,
            indices.types(&member.results)?,
        );
        declarations.function(
            function_base
                .checked_add(indices.functions[&id])
                .ok_or(Error::IndexOverflow)?,
        );
        let mut body = enc::Function::new_with_locals_types(indices.types(&member.locals)?);
        for part in &member.code {
            match part {
                Fragment::Bytes(bytes) => body.raw(bytes.iter().copied()),
                Fragment::StructNew(id) => {
                    body.instruction(&Op::StructNewDefault(indices.heap(*id)?))
                }
                Fragment::StructGet(id, field) => body.instruction(&Op::StructGet {
                    struct_type_index: indices.heap(*id)?,
                    field_index: *field,
                }),
                Fragment::StructSet(id, field) => body.instruction(&Op::StructSet {
                    struct_type_index: indices.heap(*id)?,
                    field_index: *field,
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

    let mut memory = enc::MemorySection::new();
    memory.memory(enc::MemoryType {
        minimum: 1,
        maximum: None,
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    let mut globals = enc::GlobalSection::new();
    globals.global(
        enc::GlobalType {
            val_type: ValType::I32,
            mutable: true,
            shared: false,
        },
        &enc::ConstExpr::i32_const(1 << 16),
    );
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
        .section(&memory)
        .section(&globals)
        .section(&exports)
        .section(&code);
    Ok(module.finish())
}

fn numbered<K: Ord>(keys: impl Iterator<Item = K>) -> Result<BTreeMap<K, u32>, Error> {
    keys.enumerate().map(|(i, k)| Ok((k, index(i)?))).collect()
}

struct Indices {
    heap: BTreeMap<Exact, u32>,
    functions: BTreeMap<BodyId, u32>,
}

impl Indices {
    fn heap(&self, id: Exact) -> Result<u32, Error> {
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
