use super::*;

impl Projection {
    pub(crate) fn heap_id(&self, module: &mir::Module, ty: &mir::Type) -> HeapTypeId {
        self.heap[&exact_type_record(module, ty).id()]
    }

    pub(crate) fn closure(&self, module: &mir::Module, id: mir::ClosureClassId) -> HeapTypeId {
        self.heap[&generated_exact_type_record(
            module,
            mir::GeneratedExactTypeLocation::Closure(id),
        )
        .id()]
    }

    fn methods(&self, slots: &[mir::TableSlot]) -> StorageResult<Vec<BodyRef>> {
        slots
            .iter()
            .map(|slot| {
                let body = match slot {
                    mir::TableSlot::Function(id) => self.bodies.get(id),
                    mir::TableSlot::External(id) => self.external.get(id),
                    mir::TableSlot::Runtime(_) => None,
                };
                body.copied()
                    .map(Into::into)
                    .ok_or(Invalid("missing Wasm dispatch method"))
            })
            .collect()
    }

    pub(super) fn dispatch(
        &mut self,
        module: &mir::Module,
        roots: &IdentityRoots<'_>,
        info: &mut ModuleInfo,
    ) -> StorageResult<()> {
        let any = module
            .meta
            .source_exact_types
            .get(&mir::Type::Any)
            .map(|r| self.heap[&r.identity_record().id()]);
        for (id, class) in module.classes.iter() {
            let ty = class.physical_type(id);
            let owner = self.heap_id(module, &ty);
            let heap = &mut info.heap[owner];
            if heap.imported {
                continue;
            }
            heap.diagnostic_name = Some(class.name.clone());
            heap.base = class
                .base_class()
                .map(|id| self.heap_id(module, &module.classes[id].physical_type(id)))
                .or_else(|| any.filter(|root| *root != owner));
            if !class.vtable.is_empty() {
                heap.dispatch
                    .insert(heap.exact.into(), self.methods(&class.vtable)?);
            }
            let tables = class
                .itables
                .iter()
                .map(|table| Ok((table.interface, self.methods(&table.slots)?)))
                .collect::<StorageResult<HashMap<_, _>>>()?;
            for &interface in tables.keys() {
                let view = exact_type_record(module, &mir::Type::Interface(interface)).id();
                let slots = self
                    .interfaces
                    .entries(interface, &tables)
                    .map(|entry| entry.map(|(_, body)| *body))
                    .collect::<StorageResult<Vec<_>>>()?;
                heap.dispatch.insert(view.into(), slots);
            }
        }
        for (id, class) in module.closure_classes.iter() {
            if !roots.emits_closure(id) {
                continue;
            }
            let owner = self.closure(module, id);
            let heap = &mut info.heap[owner];
            heap.base = any;
            let mut fields = Vec::with_capacity(class.captures.len());
            for field in &class.captures {
                let index = u32::try_from(heap.fields.len())
                    .map_err(|_| Invalid("Wasm capture index overflow"))?;
                fields.push(Field { owner, index });
                heap.fields
                    .extend(components(&nullable(self.ty(module, &field.ty))).map_err(Invalid)?);
            }
            self.captures.insert(id, fields);
            let invoke = module.closure_invoke_functions[class.invoke].function;
            for (signature, body) in std::iter::once((class.function_type, invoke))
                .chain(class.bridges.iter().map(|b| (b.target, b.function)))
            {
                let key = exact_type_record(module, &mir::Type::Function(signature)).id();
                let body = self
                    .bodies
                    .get(&body)
                    .ok_or(Invalid("missing Wasm closure body"))?;
                heap.dispatch.insert(key.into(), vec![(*body).into()]);
            }
        }
        Ok(())
    }
}
