use super::*;
mod arrays;
mod callbacks;
mod constants;
mod dispatch;
mod hierarchy;
mod host;
mod linear;
mod selection;
mod startup;
mod statics;
mod type_groups;
use selection::{Selected, select};

use enc::{Instruction as Op, ValType};
use std::collections::BTreeMap;

/// The selected external roots and the GC module come from one reachability walk.
#[derive(Debug)]
pub struct Assembly {
    pub module: Vec<u8>,
    pub fixed_size: u32,
    /// Some(0) means this program calls C slots but contributes none.
    pub table_entries: Option<u32>,
    pub fixed_alignment: u32,
    pub c_imports: BTreeMap<String, CallAbi<TypeRef>>,
}

/// Resolve selected definitions in persistent identity order. A relocation
/// contributes its final LEB width to the newly encoded body and section.
/// Supply the members in the graph's canonical dependency-first order.
pub fn assemble(objects: &[Members], entry: Entry<BodyRef>) -> Result<Assembly, Error> {
    let startup = startup::Startup::new(objects, entry);
    let layouts = selection::layouts(objects)?;
    let mut tests = hierarchy::TypeTests::new(objects, &layouts)?;
    let mut selected = select(objects, &layouts, startup.roots())?;
    let gateway = startup.gateway(&mut selected)?;
    let Selected {
        pointers,
        scratch,
        callbacks,
        globals: storages,
        heap,
        functions,
        mut dispatch,
        task,
        keys,
        tag,
        host,
        c,
        constants,
    } = selected;
    let mixed = !c.is_empty();
    let share_table = mixed && pointers.is_some();
    let base = linear::Base {
        memory: mixed.then_some(0),
        table: share_table.then_some(1),
    };
    let stack = base.global(0)?;
    let task_global = base.global(index(constants.len() + 1)?)?;
    let allocator = (base.imported() && scratch).then_some(index(host.len())?);
    let c_start = host.len() + if allocator.is_some() { 2 } else { 0 };
    let keys = numbered(keys.into_iter())?;
    let order = hierarchy::order(&heap)?;
    let mut functions_by_id = numbered(functions.keys().copied())?;
    let import_count = index(c_start + c.len())?;
    for i in functions_by_id.values_mut() {
        *i = i.checked_add(import_count).ok_or(Error::IndexOverflow)?;
    }
    let mut indices = Indices {
        function_import_count: import_count,
        c_imports: c
            .keys()
            .enumerate()
            .map(|(n, &id)| Ok((id, index(c_start + n)?)))
            .collect::<Result<_, Error>>()?,
        imports: numbered(host.into_iter())?,
        columns: Default::default(),
        constants: constants
            .keys()
            .enumerate()
            .map(|(i, &id)| Ok((id, base.global(index(i + 1)?)?)))
            .collect::<Result<_, Error>>()?,
        nominal: numbered(heap.keys().copied())?,
        heap: numbered(order.iter().copied())?,
        functions: functions_by_id,
    };

    let mut types = enc::TypeSection::new();
    let mut group = order
        .iter()
        .map(|id| indices.subtype(heap[id]))
        .collect::<Result<Vec<_>, Error>>()?;
    indices.arrays(&heap, &mut group)?;
    dispatch.types(&indices, &mut group, usize::from(share_table))?;
    let mut next_type = index(group.len())?;
    type_groups::emit(group, &mut types, &mut indices, &mut dispatch);
    let mut imports = indices.imports(&mut types, &mut next_type)?;
    if share_table {
        imports.import(
            "scoop_memory",
            "table",
            enc::EntityType::Table(pointer_table_type(None)),
        );
    }
    for name in [
        base.memory.map(|_| "base"),
        base.table.map(|_| "table_base"),
    ]
    .into_iter()
    .flatten()
    {
        imports.import(
            "scoop_memory",
            name,
            enc::EntityType::Global(enc::GlobalType {
                val_type: ValType::I32,
                mutable: false,
                shared: false,
            }),
        );
    }
    if allocator.is_some() {
        types
            .ty()
            .function([ValType::I32, ValType::I32], [ValType::I32]);
        imports.import(
            "scoop_memory",
            "memalign",
            enc::EntityType::Function(host::reserve(&mut next_type)?),
        );
        types.ty().function([ValType::I32], []);
        imports.import(
            "scoop_memory",
            "free",
            enc::EntityType::Function(host::reserve(&mut next_type)?),
        );
    }
    let mut diagnostics = host::Diagnostics::default();
    diagnostics.base = base;
    diagnostics.alignment = 16;
    let mut declarations = enc::FunctionSection::new();
    let mut code = enc::CodeSection::new();
    let mut data = enc::DataSection::new();
    let mut globals = enc::GlobalSection::new();
    globals.global(
        enc::GlobalType {
            val_type: ValType::I32,
            mutable: true,
            shared: false,
        },
        &enc::ConstExpr::i32_const(1 << 16),
    );

    let mut init = indices.initialize_constants(&constants, &heap, &mut globals, &mut data)?;
    if let Some(task) = task {
        let heap_type = enc::HeapType::Concrete(indices.heap(task)?);
        let val_type = ValType::Ref(enc::RefType {
            heap_type,
            nullable: true,
        });
        globals.global(
            enc::GlobalType {
                val_type,
                mutable: true,
                shared: false,
            },
            &enc::ConstExpr::ref_null(heap_type),
        );
    }
    let statics = statics::Statics::emit(
        &indices,
        storages,
        &mut globals,
        &mut init,
        &mut diagnostics,
        &mut data,
    )?;

    let reserve = indices.function_index(index(functions.len())?)?;
    let release = allocator
        .unwrap_or(reserve)
        .checked_add(1)
        .ok_or(Error::IndexOverflow)?;
    let callback_start = reserve
        .checked_add(if allocator.is_some() { 1 } else { 2 })
        .ok_or(Error::IndexOverflow)?;
    let pointer_table = if share_table {
        0
    } else {
        dispatch.table_count()?
    };
    let addresses = pointers
        .map(|set| {
            set.into_iter()
                .enumerate()
                .map(|(n, id)| Ok((id, index(n + usize::from(!share_table))?)))
                .collect::<Result<BTreeMap<_, _>, Error>>()
        })
        .transpose()?;
    let mut signatures = std::collections::HashMap::new();
    let mut function_type = |abi: &CallAbi<TypeRef>| -> Result<u32, Error> {
        use std::collections::hash_map::Entry;
        Ok(match signatures.entry(indices.signature(abi)?) {
            Entry::Occupied(t) => *t.get(),
            Entry::Vacant(t) => {
                let (params, results) = t.key();
                types
                    .ty()
                    .function(params.iter().copied(), results.iter().copied());
                *t.insert(host::reserve(&mut next_type)?)
            }
        })
    };
    let mut c_imports = BTreeMap::new();
    for (name, abi) in c.into_values() {
        imports.import(
            "scoop_c",
            &name,
            enc::EntityType::Function(function_type(abi)?),
        );
        c_imports.insert(name, abi.clone());
    }
    for &(definition, member) in functions.values() {
        let abi = &definition.callable.abi;
        declarations.function(function_type(abi)?);
        let mut body = enc::Function::new_with_locals_types(indices.types(&member.locals)?);
        for part in &member.code {
            match part {
                Fragment::C(symbol) => body.instruction(&Op::Call(indices.c_imports[symbol])),
                Fragment::Host(import) => body.instruction(&Op::Call(indices.imports[import])),
                Fragment::PrintTrace { owner, local } => {
                    diagnostics.print(&mut body, &mut data, &indices, &heap, *owner, *local)?
                }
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
                Fragment::ContextKey(key) => body.instruction(&Op::I32Const(keys[key] as i32)),
                Fragment::StaticAddress(id)
                | Fragment::StaticGet(id)
                | Fragment::StaticSet(id)
                | Fragment::Enter(id)
                | Fragment::Finish(id, _)
                | Fragment::Cycle(id) => statics.access(&mut body, *id, part)?,
                Fragment::ReserveLinear => body.instruction(&Op::Call(reserve)),
                Fragment::ReleaseLinear => body.instruction(&Op::Call(release)),
                Fragment::StackLoad => body.instruction(&Op::GlobalGet(stack)),
                Fragment::StackStore => body.instruction(&Op::GlobalSet(stack)),
                Fragment::StackAddress => base.absolute(body.instruction(&Op::GlobalGet(stack))),
                Fragment::TaskLoad(_) => body.instruction(&Op::GlobalGet(task_global)),
                Fragment::TaskStore(_) => body.instruction(&Op::GlobalSet(task_global)),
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
                Fragment::Callback(op) => body.instruction(&Op::Call(
                    callback_start
                        .checked_add(*op as u32)
                        .ok_or(Error::IndexOverflow)?,
                )),
                Fragment::CastNullable(id) => body.instruction(&Op::RefCastNullable(
                    enc::HeapType::Concrete(indices.heap(*id)?),
                )),
                Fragment::Cast(id) => body.instruction(&Op::RefCastNonNull(
                    enc::HeapType::Concrete(indices.heap(*id)?),
                )),
                Fragment::Matches { target, local } => {
                    tests.emit(&mut body, &indices, *target, *local)?
                }
                Fragment::StructGet(id, field) => body.instruction(&Op::StructGet {
                    struct_type_index: indices.heap(*id)?,
                    field_index: field.checked_add(1).ok_or(Error::IndexOverflow)?,
                }),
                Fragment::StructSet(id, field) => body.instruction(&Op::StructSet {
                    struct_type_index: indices.heap(*id)?,
                    field_index: field.checked_add(1).ok_or(Error::IndexOverflow)?,
                }),
                Fragment::FunctionAddress(id) => {
                    body.instruction(&Op::I32Const(
                        addresses.as_ref().expect("selected address")[id] as i32,
                    ));
                    if let Some(global) = base.table {
                        body.instruction(&Op::GlobalGet(global))
                            .instruction(&Op::I32Add);
                    }
                    &mut body
                }
                Fragment::Indirect(abi) => body.instruction(&Op::CallIndirect {
                    type_index: function_type(abi)?,
                    table_index: pointer_table,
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

    let sentinel = if let Some(memalign) = allocator {
        types.ty().function([ValType::I64], [ValType::I32]);
        declarations.function(host::reserve(&mut next_type)?);
        code.function(&linear::reserve_in_c(memalign));
        None
    } else if scratch {
        let sentinel = diagnostics.reserve(16)?;
        types.ty().function([ValType::I64], [ValType::I32]);
        declarations.function(host::reserve(&mut next_type)?);
        code.function(&linear::reserve(sentinel));
        types.ty().function([ValType::I32], []);
        declarations.function(host::reserve(&mut next_type)?);
        code.function(&linear::release());
        Some(sentinel)
    } else {
        None
    };
    if callbacks {
        let registry = callbacks::Registry {
            table: dispatch
                .table_count()?
                .checked_add(u32::from(addresses.is_some()))
                .ok_or(Error::IndexOverflow)?,
            head: base.global(globals.len())?,
            reserve,
            release,
        };
        registry.emit(
            &mut types,
            &mut next_type,
            &mut globals,
            &mut declarations,
            &mut code,
        )?;
    }
    let (mut tables, mut elements) =
        dispatch.populate(&indices, &heap, &functions, &mut declarations, &mut code)?;
    let mut table_entries = None;
    if let Some(addresses) = addresses {
        let offset = if let Some(global) = base.table {
            table_entries = Some(index(addresses.len())?);
            enc::ConstExpr::global_get(global)
        } else {
            tables.table(pointer_table_type(Some(u64::from(index(
                addresses.len() + 1,
            )?))));
            enc::ConstExpr::i32_const(1)
        };
        let entries: Vec<_> = addresses.keys().map(|id| indices.functions[id]).collect();
        if !entries.is_empty() {
            elements.active(
                Some(pointer_table),
                &offset,
                enc::Elements::Functions(entries.into()),
            );
        }
    }
    if callbacks {
        // Slot zero terminates the free list. An i31 can name every slot.
        tables.table(enc::TableType {
            element_type: enc::RefType::ANYREF,
            minimum: 1,
            maximum: Some(1 << 31),
            table64: false,
            shared: false,
        });
    }
    let entry_index = if let Some(gateway) = gateway {
        let index = indices.function_index(declarations.len())?;
        types.ty().function([], [ValType::I32]);
        declarations.function(host::reserve(&mut next_type)?);
        code.function(&gateway.emit(&startup, &indices, &mut diagnostics, &mut data, &heap)?);
        index
    } else {
        indices.functions[&entry.main]
    };
    if let Some(sentinel) = sentinel {
        let start = diagnostics
            .reserve(0)?
            .checked_next_multiple_of(16)
            .ok_or(Error::IndexOverflow)?;
        data.active(
            0,
            &enc::ConstExpr::i32_const((sentinel + 4) as i32),
            start.to_le_bytes(),
        );
    }
    let mut memory = enc::MemorySection::new();
    let memory_type = enc::MemoryType {
        minimum: diagnostics.pages(),
        maximum: None,
        memory64: false,
        shared: false,
        page_size_log2: None,
    };
    if base.imported() {
        imports.import(
            "scoop_memory",
            "memory",
            enc::EntityType::Memory(memory_type),
        );
        diagnostics.initialize(&mut init);
    } else {
        memory.memory(memory_type);
    }
    let mut tags = enc::TagSection::new();
    if let Some(tag) = tag {
        let func_type_idx = host::reserve(&mut next_type)?;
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
    let start = if !constants.is_empty() || statics.needs_init || !diagnostics.segments.is_empty() {
        let function_index = indices.function_index(declarations.len())?;
        let ty = host::reserve(&mut next_type)?;
        types.ty().function([], []);
        declarations.function(ty);
        init.instruction(&Op::End);
        code.function(&init);
        Some(enc::StartSection { function_index })
    } else {
        None
    };
    let mut exports = enc::ExportSection::new();
    exports.export("memory", enc::ExportKind::Memory, 0);
    exports.export("scoop_main", enc::ExportKind::Func, entry_index);

    let mut module = enc::Module::new();
    module.section(&types);
    if !imports.is_empty() {
        module.section(&imports);
    }
    module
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
    Ok(Assembly {
        module: module.finish(),
        fixed_size: diagnostics.reserve(0)?,
        table_entries,
        fixed_alignment: diagnostics.alignment,
        c_imports,
    })
}

fn pointer_table_type(size: Option<u64>) -> enc::TableType {
    enc::TableType {
        element_type: enc::RefType::FUNCREF,
        table64: false,
        minimum: size.unwrap_or(1),
        maximum: size,
        shared: false,
    }
}

fn numbered<K: Ord>(keys: impl Iterator<Item = K>) -> Result<BTreeMap<K, u32>, Error> {
    keys.enumerate().map(|(i, k)| Ok((k, index(i)?))).collect()
}

struct Indices {
    function_import_count: u32,
    imports: BTreeMap<HostImport, u32>,
    c_imports: BTreeMap<CRef, u32>,
    constants: BTreeMap<ConstantRef, u32>,
    columns: BTreeMap<TypeRef, Vec<(u32, bool)>>,
    nominal: BTreeMap<TypeRef, u32>,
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

    fn nominal(&self, id: TypeRef) -> Result<i32, Error> {
        self.nominal
            .get(&id)
            .map(|&id| id as i32)
            .ok_or(Error::MissingHeapType(id))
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
