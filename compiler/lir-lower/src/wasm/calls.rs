//! Only materialized definitions and actual dynamic calls request Wasm ABIs.
use super::*;
use crate::abi::logical::{self, DynamicCall, Signature};

#[derive(Default)]
pub(crate) struct Bindings {
    definitions: HashMap<BodyId, CallRequestId>,
    externs: HashMap<mir::ExternFunctionId, (CRef, CallRequestId)>,
    dynamic: HashMap<DynamicCall, CallRequestId>,
    pointers: HashMap<mir::FunctionTypeId, CallRequestId>,
    pub(crate) callbacks: HashMap<mir::ForeignCallbackBridgeId, BodyId>,
    pub(crate) addresses: HashMap<mir::CallbackBridgeId, BodyId>,
}

impl Bindings {
    pub(super) fn bind_addresses(
        &mut self,
        module: &mir::Module,
        projection: &Projection,
        info: &mut ModuleInfo,
        plans: &CallPlans,
    ) -> StorageResult<()> {
        use mir::StaticCallbackTarget as Target;
        for (id, callback) in module.callback_bridges.iter() {
            let plan = self.pointer(plans, callback.signature)?;
            let direct = plan
                .parameters
                .iter()
                .chain(&plan.result)
                .all(|transfer| matches!(transfer, CTransfer::Scalar(Conversion::Identity)));
            let target = match callback.target {
                Target::Local {
                    source,
                    bridge_function,
                } => {
                    let Some(&source) = projection.bodies.get(&source) else {
                        continue;
                    };
                    if direct {
                        source
                    } else {
                        let Some(&body) = projection.bridge_bodies.get(&bridge_function) else {
                            continue;
                        };
                        info.c_entries.insert(
                            source,
                            CEntry {
                                body,
                                plan,
                                kind: CEntryKind::Static,
                            },
                        );
                        body
                    }
                }
                Target::External {
                    source,
                    bridge_function,
                } => {
                    if direct {
                        *projection
                            .external
                            .get(&source)
                            .ok_or(Invalid("missing static function"))?
                    } else {
                        let body = *projection
                            .external
                            .get(&bridge_function)
                            .ok_or(Invalid("missing external static bridge"))?;
                        let import = info
                            .imports
                            .get(&body.into())
                            .ok_or(Invalid("missing external C entry"))?;
                        if import.abi != info.member_abi(&plan.abi) {
                            return Err(Invalid("external static entry ABI mismatch"));
                        }
                        body
                    }
                }
            };
            self.addresses.insert(id, target);
        }
        for (id, bridge) in module.foreign_callback_bridges.iter() {
            let adapter = &module.foreign_callback_adapters[bridge.adapter];
            let Some(&source) = projection.bodies.get(&adapter.function) else {
                continue;
            };
            let trampoline = lir::ManagedCallbackTrampolineIdentity::new(
                module.cone,
                projection.callbacks[&bridge.native_signature],
                scoop_identity::CallbackParameterIndex::new(bridge.context_index),
            )
            .map_err(|_| Invalid("callback entry identity"))?;
            let body = BodyId::from_bridge_entry(trampoline.entry().primary_record().id())
                .map_err(|_| Invalid("callback body identity"))?;
            self.callbacks.insert(id, body);
            // Equal signatures and context positions can use the same adapter.
            // It only dispatches the closure obtained from the registration.
            if info.identity.contains_key(&body) {
                continue;
            }
            let plan = self.pointer(plans, bridge.native_signature)?;
            let ty = projection.ty(
                module,
                &module.function_types[bridge.native_signature].return_type,
            );
            let result = LinearLayout::project(projection.data, &ty)?
                .ok_or(Invalid("managed reference in C result"))?;
            let kind = CEntryKind::Callback {
                context_index: bridge.context_index,
                result,
            };
            info.identity.insert(
                body,
                BodyIdentity {
                    linkage: Linkage::Strong,
                    source: info.identity[&source].source.clone(),
                },
            );
            info.c_entries.insert(source, CEntry { body, plan, kind });
        }
        Ok(())
    }

    pub(crate) fn pointer(
        &self,
        plans: &CallPlans,
        id: mir::FunctionTypeId,
    ) -> StorageResult<std::sync::Arc<CCallPlan>> {
        match self.pointers.get(&id).and_then(|&key| plans.get(key)) {
            Some(CallPlan::C(plan)) => Ok(plan.clone()),
            _ => Err(Invalid("missing C pointer call plan")),
        }
    }

    pub(crate) fn c_call<'a>(
        &self,
        plans: &'a CallPlans,
        id: mir::ExternFunctionId,
    ) -> StorageResult<(CRef, &'a CCallPlan)> {
        let &(symbol, request) = self
            .externs
            .get(&id)
            .ok_or(Invalid("unbound external C function"))?;
        match plans.get(request) {
            Some(CallPlan::C(plan)) => Ok((symbol, plan)),
            _ => Err(Invalid("missing Wasm C call plan")),
        }
    }

    pub(super) fn c_signatures(
        &self,
        plans: &CallPlans,
    ) -> StorageResult<std::collections::BTreeMap<CRef, std::sync::Arc<CCallPlan>>> {
        self.externs
            .values()
            .map(|&(symbol, request)| match plans.get(request) {
                Some(CallPlan::C(plan)) => Ok((symbol, plan.clone())),
                _ => Err(Invalid("missing C call plan")),
            })
            .collect()
    }

    fn scoop(plans: &CallPlans, id: CallRequestId) -> StorageResult<std::sync::Arc<CallAbi>> {
        match plans.get(id) {
            Some(CallPlan::Scoop(abi)) => Ok(abi.clone()),
            _ => Err(Invalid("missing Wasm function signature")),
        }
    }

    pub(crate) fn definition(
        &self,
        plans: &CallPlans,
        body: BodyId,
    ) -> StorageResult<std::sync::Arc<CallAbi>> {
        Self::scoop(plans, self.definitions[&body])
    }

    pub(crate) fn dynamic(
        &self,
        plans: &CallPlans,
        key: &DynamicCall,
    ) -> StorageResult<std::sync::Arc<CallAbi>> {
        let id = self
            .dynamic
            .get(key)
            .ok_or(Invalid("unplanned Wasm dispatch"))?;
        Self::scoop(plans, *id)
    }
}

fn c_input(
    module: &mir::Module,
    ty: &mir::Type,
    bind: &mut impl FnMut(lir::ValueShape) -> lir::AbiPlanningValueId<lir::LirType>,
) -> CValueInput {
    let value = bind(value_shape(module, ty));
    let mut scalar = ty;
    while let mir::Type::Struct(id) = scalar {
        let mir::StructRepresentation::Declared(record) = &module.structs[*id].representation
        else {
            break;
        };
        let [field] = record.fields.as_slice() else {
            return CValueInput { value, leaf: None };
        };
        scalar = &field.ty;
    }
    CValueInput {
        value,
        leaf: Some(bind(value_shape(module, scalar))),
    }
}

pub(super) fn prepare(
    module: &mir::Module,
    projection: &Projection,
    target: GcTarget,
    external: &HashMap<mir::ExternalCallableUseId, (Vec<mir::Type>, mir::Type)>,
    native: &lir::NativeExternalMetadata,
) -> StorageResult<(PlanningInput, Bindings)> {
    let mut planning = PlanningInput {
        target,
        values: Arena::new(),
        requests: Arena::new(),
    };
    let mut bindings = Bindings::default();
    let mut values = HashMap::new();
    let mut bind = |shape: lir::ValueShape| {
        *values.entry(shape.clone()).or_insert_with(|| {
            let storage = projection.bound(module, &shape);
            planning
                .values
                .alloc(lir::AbiPlanningValue { shape, storage })
        })
    };
    let mut pointers = std::collections::BTreeSet::new();
    let mut request = |name: String, signature: Signature| {
        planning.requests.alloc(CallRequest::Scoop {
            name,
            parameters: signature.parameters.into_iter().map(&mut bind).collect(),
            result: bind(signature.result),
        })
    };
    for &id in &module.top_level {
        let Some(&body) = projection.bodies.get(&id) else {
            continue;
        };
        let function = &module.functions[id];
        bindings.definitions.entry(body).or_insert_with(|| {
            request(
                function.name.clone(),
                Signature::definition(module, function),
            )
        });
        for key in logical::dynamic_calls(module, function) {
            if let DynamicCall::Pointer(id) = key {
                pointers.insert(id);
                continue;
            }
            let std::collections::hash_map::Entry::Vacant(entry) = bindings.dynamic.entry(key)
            else {
                continue;
            };
            if let DynamicCall::Virtual(logical::MethodCallable::Local(id)) = entry.key()
                && let Some(body) = projection.bodies.get(id)
            {
                let method = &module.functions[*id];
                let plan = bindings.definitions.entry(*body).or_insert_with(|| {
                    request(method.name.clone(), Signature::definition(module, method))
                });
                entry.insert(*plan);
                continue;
            }
            let signature = entry.key().signature(module, |id| {
                let (parameters, result) = external
                    .get(&id)
                    .ok_or(Invalid("unbound imported method"))?;
                Ok(Signature::new(module, parameters, result))
            })?;
            entry.insert(request(
                format!("{} (indirect call)", function.name),
                signature,
            ));
        }
    }
    let mut c_request =
        |name: String, params: &[mir::Type], result: &mir::Type| -> StorageResult<CallRequestId> {
            let signature = crate::abi::prepare::c_request(
                params,
                (result != &mir::Type::Unit).then_some(result),
                |ty| Ok(c_input(module, ty, &mut bind)),
            )?;
            Ok(planning.requests.alloc(CallRequest::C { name, signature }))
        };
    for (id, ext) in module.extern_functions.iter() {
        if !matches!(ext.abi, mir::ExternAbi::C(_)) {
            continue;
        }
        let contract = native
            .contract(ext.source_contract.id())
            .ok_or(Invalid("missing C contract"))?;
        let request = c_request(
            ext.native_symbol.clone(),
            &ext.params,
            ext.result.native_type(),
        )?;
        bindings
            .externs
            .insert(id, (contract.symbol_id().into(), request));
    }
    pointers.extend(
        module
            .callback_bridges
            .iter()
            .map(|(_, callback)| callback.signature),
    );
    pointers.extend(
        module
            .foreign_callback_bridges
            .iter()
            .map(|(_, callback)| callback.native_signature),
    );
    for id in pointers {
        let ty = &module.function_types[id];
        let request = c_request(
            "C function pointer".into(),
            &ty.parameter_types,
            &ty.return_type,
        )?;
        bindings.pointers.insert(id, request);
    }
    Ok((planning, bindings))
}
