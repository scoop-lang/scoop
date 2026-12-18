//! WebAssembly GC projection of the same MIR materialization roots as native.
use super::*;
use StorageLoweringError::InvalidRepresentation as Invalid;
use lir::wasm::*;
use scoop_identity::PersistentCallableBodyId as BodyId;

pub struct Prepared<'a> {
    module: &'a mir::Module,
    planning: PlanningInput,
    requests: calls::Bindings,
    projection: Projection,
    info: ModuleInfo,
}

pub(crate) struct Projection {
    structs: HashMap<mir::StructId, lir::LirType>,
    pub frames: HashMap<mir::FunctionId, (crate::frame_places::FramePlaces, Field)>,
    pub linear_globals: std::collections::HashSet<mir::GlobalId>,
    pub globals: HashMap<mir::GlobalId, StaticRef>,
    pub data: &'static lir::TargetDataLayout,
    pub heap: HashMap<scoop_identity::PersistentExactTypeId, HeapTypeId>,
    fields: HashMap<mir::ClassId, Vec<Field>>,
    pub constants: HashMap<mir::ImmortalConstId, ConstantRef>,
    pub throwable: Option<HeapTypeId>,
    pub interfaces: crate::dispatch::InterfaceLayouts,
    pub captures: HashMap<mir::ClosureClassId, Vec<Field>>,
    pub bodies: HashMap<mir::FunctionId, BodyId>,
    bridge_bodies: HashMap<mir::FunctionId, BodyId>,
    callbacks: native_abi::CallbackSignatures,
    pub external: HashMap<mir::ExternalCallableUseId, BodyId>,
}

fn array_layout(
    data: &'static lir::TargetDataLayout,
    layout: &mut HeapType,
    element: &lir::LirType,
    mutable: bool,
) -> StorageResult<()> {
    layout.fields.push(Component::I64);
    layout.columns = Some(
        if let Some(element) = LinearLayout::project(data, element)? {
            // Borrowable arrays have a linear address and exactly one GC column per lane.
            let columns = element.fields.iter().map(|field| field.kind).collect();
            layout.fields.push(Component::I32);
            layout.borrow = Some(BorrowLayout { element, mutable });
            columns
        } else {
            columns(data, element).map_err(Invalid)?
        },
    );
    Ok(())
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
        native_externals: Default::default(),
        c_signatures: Default::default(),
        c_entries: Default::default(),
        relations: Default::default(),
        globals: Default::default(),
        constants: Default::default(),
        identity: Default::default(),
        imports: Default::default(),
        target,
        heap: Arena::new(),
    };
    let mut projection = Projection {
        structs: Default::default(),
        frames: Default::default(),
        linear_globals: Default::default(),
        globals: Default::default(),
        data: target.layout,
        heap: HashMap::new(),
        constants: HashMap::new(),
        throwable: None,
        interfaces: crate::dispatch::InterfaceLayouts::new(module)?,
        captures: HashMap::new(),
        bodies: HashMap::new(),
        bridge_bodies: HashMap::new(),
        callbacks: Default::default(),
        fields: HashMap::new(),
        external: HashMap::new(),
    };
    // A source use of Any or String need not materialize the ClassDef.
    // When linking core, use its class and method tables even for those uses.
    let provider_for = |record: &mir::SourceExactTypeIdentity| match record.owner() {
        mir::SourceExactTypeOwner::Cone(provider) if provider != module.cone => Some(provider),
        _ => None,
    };
    // Bind every nominal reference before visiting any recursive field.
    let mut declare = |exact, imported| {
        projection.heap.entry(exact).or_insert_with(|| {
            info.heap.alloc(HeapType {
                diagnostic_name: None,
                borrow: None,
                imported,
                exact,
                fields: vec![],
                columns: None,
                base: None,
                dispatch: Default::default(),
            })
        });
    };
    for (id, definition) in module.classes.iter() {
        let ty = definition.physical_type(id);
        let imported = module
            .meta
            .source_exact_types
            .get(&ty)
            .and_then(provider_for)
            .is_some();
        declare(exact_type_record(module, &ty).id(), imported);
    }
    for record in module.meta.source_exact_types.iter() {
        if matches!(
            record.ty(),
            mir::Type::Interface(_) | mir::Type::Function(_) | mir::Type::Any | mir::Type::String
        ) {
            declare(
                record.identity_record().id(),
                matches!(record.ty(), mir::Type::Any | mir::Type::String)
                    && provider_for(record)
                        .is_some_and(|provider| dependencies.contains_key(&provider)),
            );
        }
    }
    for record in module.meta.generated_exact_types.iter() {
        use mir::GeneratedExactTypeLocation as Location;
        if match record.location() {
            Location::Context(_) => true,
            Location::Closure(id) => roots.emits_closure(id),
            _ => false,
        } {
            declare(record.exact_record().id(), false);
        }
    }
    projection.bind_records(module)?;
    (info.native_externals, projection.callbacks) =
        native_abi::wasm_externals(module, target, &projection)?;
    for (id, definition) in module.classes.iter() {
        if matches!(
            definition.representation,
            mir::ClassRepresentation::Intrinsic(mir::IntrinsicClassRepresentation::Throwable)
        ) {
            projection.throwable = Some(projection.heap_id(module, &mir::Type::Class(id)));
        }
        if let mir::ClassRepresentation::Declared(class) = &definition.representation {
            let owner = projection.heap[&exact_type_record(module, &mir::Type::Class(id)).id()];
            let fields = &mut info.heap[owner].fields;
            let mut indices = Vec::with_capacity(class.fields.len());
            for field in &class.fields {
                indices.push(Field {
                    owner,
                    index: u32::try_from(fields.len())
                        .map_err(|_| Invalid("Wasm field index overflow"))?,
                });
                let ty = projection.ty(module, &field.ty);
                fields.extend(components(target.layout, &nullable(ty)).map_err(Invalid)?);
            }
            projection.fields.insert(id, indices);
        } else if let mir::ClassRepresentation::Intrinsic(
            mir::IntrinsicClassRepresentation::Atomic(storage),
        ) = &definition.representation
        {
            let owner = projection.heap_id(module, &mir::Type::Class(id));
            let ty = projection.ty(module, &crate::function::atomic_payload(storage));
            info.heap[owner].fields = components(target.layout, &nullable(ty)).map_err(Invalid)?;
        } else if let Some((kind, element)) = mir::array_type(module, &mir::Type::Class(id)) {
            let owner = projection.heap_id(module, &mir::Type::Class(id));
            let ty = nullable(projection.ty(module, element));
            array_layout(
                target.layout,
                &mut info.heap[owner],
                &ty,
                kind == mir::ArrayKind::Mutable,
            )?;
        }
    }
    if let Some(record) = module.meta.source_exact_types.get(&mir::Type::String) {
        let owner = projection.heap[&record.identity_record().id()];
        array_layout(
            target.layout,
            &mut info.heap[owner],
            &lir::LirType::I8,
            false,
        )?;
    }
    for (driver, frame) in crate::frame_places::addressed_frames(module) {
        let owner = projection.heap_id(module, &mir::Type::Class(frame.class));
        let fields = &mut info.heap[owner].fields;
        let index = fields
            .len()
            .try_into()
            .map_err(|_| Invalid("frame field index overflow"))?;
        fields.push(Component::I32);
        projection
            .frames
            .insert(driver, (frame, Field { owner, index }));
    }
    for (ty, layout) in info.heap.iter().filter(|(_, layout)| layout.imported) {
        let exact = layout.exact;
        let record = module
            .meta
            .source_exact_types
            .get_by_identity(exact)
            .expect("imported source type");
        let Some(provider) = provider_for(record) else {
            unreachable!("imported nominal owner")
        };
        let fields = dependencies
            .get(&provider)
            .and_then(|view| view.heap.get(&exact.into()))
            .ok_or(LirLoweringError::MissingDependencyLayoutSelection { provider, exact })?;
        if fields.columns != info.member_columns(ty)
            || fields.fields.iter().copied().ne(info.heap[ty]
                .fields
                .iter()
                .map(|&field| info.member_type(field)))
        {
            return Err(Invalid("imported Wasm instance fields disagree with MIR").into());
        }
    }
    let mut external_signatures = HashMap::new();
    // Storage-bridge identities name the provider's C entry when the target
    // needs a conversion. Its physical signature is checked after C planning.
    let mut imported_bridges = std::collections::HashSet::new();
    let mut local_bridges = std::collections::HashSet::new();
    for (_, callback) in module.callback_bridges.iter() {
        match callback.target {
            mir::StaticCallbackTarget::External {
                bridge_function, ..
            } => {
                imported_bridges.insert(bridge_function);
            }
            mir::StaticCallbackTarget::Local {
                bridge_function, ..
            } => {
                local_bridges.insert(bridge_function);
            }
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
            .and_then(|view| view.definitions.get(&id.into()));
        if imported_bridges.contains(&root.callable()) {
            projection.external.insert(root.callable(), id);
            if let Some(definition) = definition {
                if definition.linkage != Linkage::Strong
                    || definition.callable.source != root.signature().into()
                    || definition.callable.effect != lir::GcEffect::NoGc
                {
                    return Err(LirLoweringError::ExternalCallableMismatch {
                        index,
                        provider,
                        target,
                    });
                }
                info.imports.insert(id.into(), definition.callable.clone());
            }
            continue;
        }
        let definition = definition.ok_or(LirLoweringError::MissingExternalCallable {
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
            let local = projection.plan(module, ty)?;
            if local.conversion != plan.conversion
                || local
                    .components
                    .into_iter()
                    .map(|ty| info.member_type(ty))
                    .ne(plan.components.iter().copied())
            {
                return Err(mismatch());
            }
        }
        external_signatures.insert(root.callable(), (parameters, result));
        projection.external.insert(root.callable(), id);
        info.imports
            .entry(id.into())
            .or_insert_with(|| callable.clone());
    }
    for root in input.materialization().callable_roots() {
        let id = root.function();
        if !roots.emits_function(id) {
            continue;
        }
        let owner = lowering::definition_owner(root.subject());
        let body = BodyId::from_key(&owner.body_key()).expect("validated callable identity");
        if !local_bridges.contains(&id) {
            projection.bodies.insert(id, body);
        } else {
            projection.bridge_bodies.insert(id, body);
        }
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
    }
    let (planning, requests) = calls::prepare(
        module,
        &projection,
        target,
        &external_signatures,
        &info.native_externals,
    )?;
    projection.dispatch(module, &roots, &mut info)?;
    projection.context_fields(module, &mut info)?;
    projection.constants(input, &mut info)?;
    projection.globals(module, &roots, &dependencies, &mut info)?;
    Ok(Prepared {
        module,
        projection,
        planning,
        requests,
        info,
    })
}

impl Prepared<'_> {
    pub fn abi_input(&self) -> &PlanningInput {
        &self.planning
    }

    pub fn complete(mut self, plans: CallPlans) -> StorageResult<lir::ConeLirOutput<ModuleInfo>> {
        self.info.c_signatures = self.requests.c_signatures(&plans)?;
        self.requests
            .bind_addresses(self.module, &self.projection, &mut self.info, &plans)?;
        let mut functions = Vec::with_capacity(self.projection.bodies.len());
        for &id in &self.module.top_level {
            let Some(&body) = self.projection.bodies.get(&id) else {
                continue;
            };
            let mut function = function::wasm::lower(
                self.module,
                &self.projection,
                &self.requests,
                &plans,
                id,
                body,
            )
            .map_err(|error| StorageLoweringError::Function {
                name: self.module.functions[id].name.clone(),
                error: Box::new(error),
            })?;
            control_flow::normalize(&mut function, |_| {});
            functions.push(function);
        }
        let entry = match self.module.output {
            mir::MirOutput::Library => None,
            mir::MirOutput::NativeApp { .. } => {
                return Err(Invalid("native-app requires a native target"));
            }
            mir::MirOutput::Executable { entry, arguments } => Some(Entry {
                main: self.projection.bodies[&entry],
                arguments: match arguments {
                    mir::ProgramArguments::Unused => None,
                    mir::ProgramArguments::Local(id) => Some(self.projection.bodies[&id]),
                    mir::ProgramArguments::External(id) => Some(self.projection.external[&id]),
                },
            }),
        };
        let mut units = crate::initialization::eager_units(self.module).collect::<Vec<_>>();
        units.sort_unstable_by_key(|unit| unit.identity.id());
        let eager = units
            .into_iter()
            .map(|unit| self.projection.bodies[&unit.ensure])
            .collect();
        let module = lir::Module {
            cone: self.module.cone,
            functions,
            target: self.info,
        };
        Ok(lir::ConeLirOutput::wasm_gc(
            module,
            Exports { entry, eager },
        ))
    }
}

mod calls;
pub(crate) use calls::Bindings;
mod constants;
mod dispatch;
mod globals;
mod values;
pub(crate) use values::nullable;

impl Projection {
    fn parts(&self, module: &mir::Module, ty: &mir::Type) -> StorageResult<Vec<Component>> {
        components(self.data, &self.ty(module, ty)).map_err(Invalid)
    }

    pub fn linear_layout(&self, ty: &lir::LirType) -> StorageResult<LinearLayout> {
        LinearLayout::project(self.data, ty)?
            .ok_or(Invalid("no linear storage for a managed reference"))
    }
}
