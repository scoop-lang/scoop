//! Select a method only when both its call site and its concrete receiver
//! survive linking. Table entries are immutable engine references, installed
//! before any user initializer runs.
use super::*;
use std::collections::{BTreeSet, btree_map::Entry};

type View = DispatchView<TypeRef>;
type Layouts<'a> = BTreeMap<TypeRef, &'a HeapLayout>;
type Functions<'a> = BTreeMap<BodyRef, (&'a Definition, &'a FunctionMember)>;

#[derive(Default)]
pub(super) struct Dispatch {
    allocated: BTreeSet<TypeRef>,
    views: BTreeMap<View, Plan>,
}

#[derive(Default)]
struct Plan {
    methods: BTreeMap<u32, Method>,
    ty: u32,
    table: u32,
}

struct Method {
    signature: CallAbi<TypeRef>,
    implementations: BTreeMap<TypeRef, BodyRef>,
    ty: u32,
    field: u32,
}

impl Method {
    fn bind(
        &mut self,
        owner: TypeRef,
        view: View,
        slot: u32,
        layouts: &Layouts<'_>,
        queue: &mut Vec<BodyRef>,
    ) -> Result<(), Error> {
        let Some(entries) = entries(owner, view, layouts)? else {
            return Ok(());
        };
        let body = *entries
            .get(slot as usize)
            .ok_or(Error::InvalidSignature("missing method slot"))?;
        self.implementations.insert(owner, body);
        queue.push(body);
        Ok(())
    }
}

fn entries<'a>(
    owner: TypeRef,
    view: View,
    layouts: &Layouts<'a>,
) -> Result<Option<&'a [BodyRef]>, Error> {
    let layout = |id| layouts.get(&id).copied().ok_or(Error::MissingHeapType(id));
    let mut current = owner;
    let mut seen = BTreeSet::new();
    loop {
        if !seen.insert(current) {
            return Err(Error::ConflictingHeapType(current));
        }
        let class = layout(current)?;
        if let DispatchView::Virtual(base) = view {
            if current == base {
                return Ok(layout(owner)?.dispatch.get(&owner).map(Vec::as_slice));
            }
        } else if let Some(methods) = class.dispatch.get(&view.owner()) {
            return Ok(Some(methods));
        }
        let Some(parent) = class.base else {
            return Ok(None);
        };
        current = parent;
    }
}

impl Dispatch {
    pub fn interface(&mut self, owner: TypeRef) {
        self.views.entry(View::Interface(owner)).or_default();
    }

    pub fn allocate(
        &mut self,
        owner: TypeRef,
        layouts: &Layouts<'_>,
        queue: &mut Vec<BodyRef>,
    ) -> Result<(), Error> {
        if self.allocated.insert(owner) {
            for (&view, plan) in &mut self.views {
                for (&slot, method) in &mut plan.methods {
                    method.bind(owner, view, slot, layouts, queue)?;
                }
            }
        }
        Ok(())
    }

    pub fn request(
        &mut self,
        view: View,
        slot: u32,
        signature: &CallAbi<TypeRef>,
        layouts: &Layouts<'_>,
        queue: &mut Vec<BodyRef>,
    ) -> Result<(), Error> {
        match self.views.entry(view).or_default().methods.entry(slot) {
            Entry::Occupied(prev) => {
                if prev.get().signature != *signature {
                    return Err(Error::InvalidSignature("conflicting slot signatures"));
                }
            }
            Entry::Vacant(v) => {
                let method = v.insert(Method {
                    signature: signature.clone(),
                    implementations: Default::default(),
                    ty: 0,
                    field: 0,
                });
                for &owner in &self.allocated {
                    method.bind(owner, view, slot, layouts, queue)?;
                }
            }
        }
        Ok(())
    }

    pub fn resolve_receivers(&mut self, functions: &Functions<'_>) -> Result<(), Error> {
        let mut defaults = BTreeSet::new();
        for (view, plan) in &self.views {
            for method in plan.methods.values() {
                for id in method.implementations.values() {
                    let signature = &functions[id].0.callable.abi;
                    // Generated zero-capture closures can point straight at
                    // their static implementation, without an environment.
                    if matches!(view, View::Closure(_))
                        && bare_function(signature, &method.signature)
                    {
                        continue;
                    }
                    let Some((receiver, args)) = signature.parameters.split_first() else {
                        return Err(Error::ConflictingSignature(*id));
                    };
                    if method.signature.parameters.get(1..) != Some(args)
                        || method.signature.result != signature.result
                    {
                        return Err(Error::ConflictingSignature(*id));
                    }
                    match receiver.components.as_slice() {
                        [MemberType::Ref(_)] => {}
                        [MemberType::Ref(_), MemberType::Ref(table)] => {
                            defaults.insert(table.heap);
                        }
                        _ => return Err(Error::ConflictingSignature(*id)),
                    }
                }
            }
        }
        for view in defaults {
            self.interface(view);
        }
        Ok(())
    }

    // A view contains the nominal number and one typed function reference per
    // reachable slot. Virtual and closure views use a separate struct because
    // their object type also carries mutable fields.
    pub fn types(
        &mut self,
        indices: &Indices,
        group: &mut Vec<enc::SubType>,
        imported_tables: usize,
    ) -> Result<(), Error> {
        for (table, (&view, plan)) in self.views.iter_mut().enumerate() {
            plan.table = index(table + imported_tables)?;
            let mut fields = vec![enc::FieldType {
                element_type: enc::StorageType::Val(ValType::I32),
                mutable: false,
            }];
            for method in plan.methods.values_mut() {
                method.ty = index(group.len())?;
                let (params, results) = indices.signature(&method.signature)?;
                group.push(final_type(enc::CompositeInnerType::Func(
                    enc::FuncType::new(params, results),
                )));
                method.field = index(fields.len())?;
                fields.push(enc::FieldType {
                    element_type: enc::StorageType::Val(ValType::Ref(reference(method.ty, false))),
                    mutable: false,
                });
            }
            let ty = final_type(enc::CompositeInnerType::Struct(enc::StructType {
                fields: fields.into_boxed_slice(),
            }));
            if let View::Interface(id) = view {
                plan.ty = indices.heap(id)?;
                group[plan.ty as usize] = ty;
            } else {
                plan.ty = index(group.len())?;
                group.push(ty);
            }
        }
        Ok(())
    }

    pub fn resolve_types(&mut self, resolve: impl Fn(u32) -> u32) {
        for plan in self.views.values_mut() {
            plan.ty = resolve(plan.ty);
            for method in plan.methods.values_mut() {
                method.ty = resolve(method.ty);
            }
        }
    }

    pub fn lookup<'b>(&self, body: &'b mut enc::Function, owner: TypeRef) -> &'b mut enc::Function {
        body.instruction(&Op::TableGet(self.views[&View::Interface(owner)].table))
            .instruction(&Op::RefAsNonNull)
    }

    pub fn call<'b>(
        &self,
        body: &'b mut enc::Function,
        view: View,
        slot: u32,
    ) -> &'b mut enc::Function {
        let plan = &self.views[&view];
        let method = &plan.methods[&slot];
        if !matches!(view, View::Interface(_)) {
            body.instruction(&Op::TableGet(plan.table));
        }
        body.instruction(&Op::StructGet {
            struct_type_index: plan.ty,
            field_index: method.field,
        })
        .instruction(&Op::CallRef(method.ty))
    }

    pub fn table_count(&self) -> Result<u32, Error> {
        index(self.views.len())
    }

    pub fn populate(
        &self,
        indices: &Indices,
        heap: &Layouts<'_>,
        functions: &Functions<'_>,
        declarations: &mut enc::FunctionSection,
        code: &mut enc::CodeSection,
    ) -> Result<(enc::TableSection, enc::ElementSection), Error> {
        let mut tables = enc::TableSection::new();
        let mut elements = enc::ElementSection::new();
        let mut adapters = BTreeMap::new();
        for (&view, plan) in &self.views {
            let element_type = reference(plan.ty, true);
            let size = u64::from(index(heap.len())?);
            tables.table(enc::TableType {
                element_type,
                table64: false,
                minimum: size,
                maximum: Some(size),
                shared: false,
            });
            for &owner in &self.allocated {
                if entries(owner, view, heap)?.is_none() {
                    continue;
                }
                let id = indices.nominal(owner)?;
                let mut ops = vec![Op::I32Const(id)];
                for method in plan.methods.values() {
                    let body = method.implementations[&owner];
                    let adapter = match adapters.entry((method.ty, body)) {
                        Entry::Occupied(v) => *v.get(),
                        Entry::Vacant(v) => {
                            let ix = indices.function_index(declarations.len())?;
                            let source = &functions[&body].0.callable.abi;
                            declarations.function(method.ty);
                            code.function(&self.adapter(
                                indices,
                                body,
                                source,
                                &method.signature,
                            )?);
                            *v.insert(ix)
                        }
                    };
                    ops.push(Op::RefFunc(adapter));
                }
                ops.push(Op::StructNew(plan.ty));
                elements.active(
                    Some(plan.table),
                    &enc::ConstExpr::i32_const(id),
                    enc::Elements::Expressions(
                        element_type,
                        vec![enc::ConstExpr::extended(ops)].into(),
                    ),
                );
            }
        }
        Ok((tables, elements))
    }

    fn adapter(
        &self,
        indices: &Indices,
        id: BodyRef,
        implementation: &CallAbi<TypeRef>,
        signature: &CallAbi<TypeRef>,
    ) -> Result<enc::Function, Error> {
        let mut body = enc::Function::new([]);
        if !bare_function(implementation, signature) {
            let [MemberType::Ref(receiver)] = signature.parameters[0].components.as_slice() else {
                return Err(Error::ConflictingSignature(id));
            };
            body.instruction(&Op::LocalGet(0));
            let target = &implementation.parameters[0].components;
            if let MemberType::Ref(object) = target[0]
                && object.heap != receiver.heap
            {
                body.instruction(&Op::RefCastNonNull(enc::HeapType::Concrete(
                    indices.heap(object.heap)?,
                )));
            }
            if let [_, MemberType::Ref(table)] = target.as_slice() {
                body.instruction(&Op::LocalGet(0))
                    .instruction(&Op::StructGet {
                        struct_type_index: indices.heap(receiver.heap)?,
                        field_index: 0,
                    });
                self.lookup(&mut body, table.heap);
            }
        }
        for i in 1..index(
            signature
                .parameters
                .iter()
                .map(|value| value.components.len())
                .sum(),
        )? {
            body.instruction(&Op::LocalGet(i));
        }
        body.instruction(&Op::Call(indices.functions[&id]))
            .instruction(&Op::End);
        Ok(body)
    }
}

fn reference(ty: u32, nullable: bool) -> enc::RefType {
    enc::RefType {
        nullable,
        heap_type: enc::HeapType::Concrete(ty),
    }
}

pub(super) fn final_type(inner: enc::CompositeInnerType) -> enc::SubType {
    enc::SubType {
        is_final: true,
        supertype_idxs: vec![],
        composite_type: enc::CompositeType {
            inner,
            shared: false,
            descriptor: None,
            describes: None,
        },
    }
}

fn bare_function(body: &CallAbi<TypeRef>, slot: &CallAbi<TypeRef>) -> bool {
    slot.parameters.get(1..) == Some(body.parameters.as_slice()) && slot.result == body.result
}
