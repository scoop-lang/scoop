//! WebAssembly GC projection of the same MIR materialization roots as native.
use super::*;
use StorageLoweringError::InvalidRepresentation as Invalid;
use lir::wasm::*;
use scoop_identity::PersistentCallableBodyId as BodyId;

pub struct Prepared<'a> {
    module: &'a mir::Module,
    planning: PlanningInput,
    projection: Projection,
    info: ModuleInfo,
}

pub(crate) struct Projection {
    pub data: &'static lir::TargetDataLayout,
    pub heap: HashMap<scoop_identity::PersistentExactTypeId, HeapTypeId>,
    pub bodies: HashMap<mir::FunctionId, BodyId>,
    pub external: HashMap<mir::ExternalCallableUseId, BodyId>,
}

pub fn prepare<'a>(
    input: &'a mir::ConeMirInput,
    target: GcTarget,
    libraries: &[Library],
) -> Result<Prepared<'a>, LirLoweringError> {
    let dependencies = crate::dependencies::wasm(input, target, libraries)?;
    let module = input.module();
    let roots = IdentityRoots::new(input);
    let mut info = ModuleInfo {
        identity: Default::default(),
        imports: Default::default(),
        target,
        heap: Arena::new(),
    };
    let mut projection = Projection {
        data: target.layout,
        heap: HashMap::new(),
        bodies: HashMap::new(),
        external: HashMap::new(),
    };
    // Bind every nominal reference before visiting any recursive field.
    for (id, definition) in module.classes.iter() {
        let ty = definition.physical_type(id);
        let exact = exact_type_record(module, &ty).id();
        let imported = matches!(module.meta.source_exact_types.get(&ty).map(|record|record.owner()),
            Some(mir::SourceExactTypeOwner::Cone(provider)) if provider!=module.cone);
        let reference = info.heap.alloc(HeapType {
            imported,
            exact,
            fields: vec![],
        });
        projection.heap.insert(exact, reference);
    }
    for (id, definition) in module.classes.iter() {
        if let mir::ClassRepresentation::Declared(class) = &definition.representation {
            let fields = &mut info.heap
                [projection.heap[&exact_type_record(module, &mir::Type::Class(id)).id()]]
                .fields;
            for field in &class.fields {
                for mut part in projection.parts(module, &field.ty)? {
                    if let Component::Ref(r) = &mut part {
                        r.nullable = true;
                    }
                    fields.push(part);
                }
            }
        }
    }
    for (ty, layout) in info.heap.iter().filter(|(_, layout)| layout.imported) {
        let exact = layout.exact;
        let record = module
            .meta
            .source_exact_types
            .get_by_identity(exact)
            .expect("imported source type");
        let mir::SourceExactTypeOwner::Cone(provider) = record.owner() else {
            unreachable!("imported nominal owner")
        };
        let fields = dependencies
            .get(&provider)
            .and_then(|view| view.heap.get(&exact.into()))
            .ok_or(LirLoweringError::MissingDependencyLayoutSelection { provider, exact })?;
        if fields.iter().copied().ne(info.heap[ty]
            .fields
            .iter()
            .map(|&field| info.member_type(field)))
        {
            return Err(Invalid("imported Wasm instance fields disagree with MIR").into());
        }
    }
    for (index, root) in input
        .materialization()
        .external_callable_roots()
        .iter()
        .enumerate()
    {
        let provider = root.provider();
        let target = root.implementation();
        let key = scoop_identity::CallableBodyKey::strong(target);
        let id = BodyId::from_key(&key).expect("validated external function");
        let definition = dependencies
            .get(&provider)
            .and_then(|view| view.definitions.get(&id.into()))
            .ok_or(LirLoweringError::MissingExternalCallable {
                index,
                provider,
                target,
            })?;
        let callable = &definition.callable;
        let (parameters, result) = external_callables::external_signature(module, index, root)?;
        let mismatch = || LirLoweringError::ExternalCallableMismatch {
            index,
            provider,
            target,
        };
        if definition.linkage != Linkage::Strong
            || callable.source != root.signature().into()
            || parameters.len() != callable.abi.parameters.len()
        {
            return Err(mismatch());
        }
        let expected = match root.gc_effect() {
            mir::GcEffect::Managed => lir::GcEffect::Managed,
            mir::GcEffect::NoGc => lir::GcEffect::NoGc,
        };
        if callable.effect != expected {
            return Err(LirLoweringError::ExternalCallableGcEffectMismatch {
                index,
                provider,
                target,
                mir: root.gc_effect(),
                lir: match callable.effect {
                    lir::GcEffect::Managed => scoop_identity::GcEffect::Managed,
                    lir::GcEffect::NoGc => scoop_identity::GcEffect::NoGc,
                },
            });
        }
        for (ty, plan) in parameters
            .iter()
            .chain([&result])
            .zip(callable.abi.parameters.iter().chain([&callable.abi.result]))
        {
            if projection
                .parts(module, ty)?
                .into_iter()
                .map(|ty| info.member_type(ty))
                .ne(plan.components.iter().copied())
            {
                return Err(mismatch());
            }
        }
        projection.external.insert(root.callable(), id);
        info.imports
            .entry(id.into())
            .or_insert_with(|| callable.clone());
    }
    let mut planning = PlanningInput {
        target,
        types: HashMap::new(),
        signatures: Default::default(),
    };
    for root in input.materialization().callable_roots() {
        let id = root.function();
        if !roots.emits_function(id) {
            continue;
        }
        let owner = lowering::definition_owner(root.subject());
        let body = BodyId::from_key(&owner.body_key()).expect("validated callable identity");
        projection.bodies.insert(id, body);
        let linkage = match owner {
            scoop_identity::CallableDefinitionOwner::Strong(_) => Linkage::Strong,
            scoop_identity::CallableDefinitionOwner::Odr(member) => {
                Linkage::Odr(member.group().into())
            }
        };
        let source = module
            .meta
            .callable_signatures
            .get(root.subject())
            .ok_or(Invalid("missing source callable signature"))?
            .signature();
        info.identity.insert(
            body,
            BodyIdentity {
                linkage,
                source: source.into(),
            },
        );
        let function = &module.functions[id];
        let mut shape = |ty: &mir::Type| {
            let shape = value_shape(module, ty);
            planning
                .types
                .entry(shape.clone())
                .or_insert_with(|| projection.ty(module, ty));
            shape
        };
        let signature = lir::ValueSignature {
            receiver: None,
            parameters: function.params.iter().map(|p| shape(&p.ty)).collect(),
            result: shape(&function.return_ty),
            is_suspend: source.effect() == scoop_identity::Effect::Suspend,
        };
        planning.signatures.insert(body, signature);
    }
    Ok(Prepared {
        module,
        projection,
        planning,
        info,
    })
}

impl Prepared<'_> {
    pub fn abi_input(&self) -> &PlanningInput {
        &self.planning
    }

    pub fn complete(self, mut plans: CallPlans) -> StorageResult<lir::ConeLirOutput<ModuleInfo>> {
        let mut functions = Vec::with_capacity(self.projection.bodies.len());
        for &id in &self.module.top_level {
            let Some(&body) = self.projection.bodies.get(&id) else {
                continue;
            };
            let signature = plans
                .remove(&body)
                .ok_or(Invalid("missing Wasm function signature"))?;
            let mut function = function::wasm::lower(
                self.module,
                &self.projection,
                &self.module.functions[id],
                body,
                signature,
            )?;
            control_flow::normalize(&mut function, |_| {});
            functions.push(function);
        }
        let entry = self
            .module
            .executable_entry()
            .map(|id| self.projection.bodies[&id]);
        let module = lir::Module {
            cone: self.module.cone,
            functions,
            target: self.info,
        };
        Ok(lir::ConeLirOutput::wasm_gc(module, Exports { entry }))
    }
}

impl Projection {
    pub fn ty(&self, module: &mir::Module, ty: &mir::Type) -> lir::LirType {
        use lir::LirType as T;
        match ty {
            mir::Type::Class(_) | mir::Type::Any | mir::Type::String => T::EngineRef(HeapRef {
                heap: self.heap[&exact_type_record(module, ty).id()],
                nullable: false,
            }),
            mir::Type::Tuple(fields) => {
                T::Aggregate(fields.iter().map(|field| self.ty(module, field)).collect())
            }
            mir::Type::Struct(id) => match &module.structs[*id].representation {
                mir::StructRepresentation::Declared(class) => T::Aggregate(
                    class
                        .fields
                        .iter()
                        .map(|field| self.ty(module, &field.ty))
                        .collect(),
                ),
                _ => value_shape(module, ty).native_type(),
            },
            _ => value_shape(module, ty).native_type(),
        }
    }

    fn parts(&self, module: &mir::Module, ty: &mir::Type) -> StorageResult<Vec<Component>> {
        components(&self.ty(module, ty)).map_err(Invalid)
    }

    pub fn geometry(&self, ty: &lir::LirType) -> StorageResult<lir::StorageGeometryV1> {
        use lir::LirType as T;
        let layout = match ty {
            T::Ptr(lir::PointerKind::Raw) => self.data.data_pointer.layout(),
            T::Ptr(lir::PointerKind::Code) => self.data.code_pointer.layout(),
            T::Aggregate(fields) => {
                let mut cursor = lir::StorageLayoutCursorV1::new(
                    self.data,
                    lir::StoragePlacementPolicyV1::Ordinary,
                )?;
                for field in fields {
                    cursor.push(self.geometry(field)?)?;
                }
                return Ok(cursor.finish()?);
            }
            _ => storage::scalar(self.data, ty)
                .ok_or(Invalid("no linear storage for a managed reference"))?,
        };
        Ok(lir::StorageGeometryV1::new(
            self.data,
            layout.size_bytes(),
            layout.alignment_bytes(),
        )?)
    }
}
