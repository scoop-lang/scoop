//! Only materialized definitions and actual dynamic calls request Wasm ABIs.
use super::*;
use crate::abi::logical::{self, DynamicCall, Signature};

#[derive(Default)]
pub(crate) struct Bindings {
    definitions: HashMap<BodyId, CallRequestId>,
    externs: HashMap<mir::ExternFunctionId, (CRef, CallRequestId)>,
    dynamic: HashMap<DynamicCall, CallRequestId>,
}

impl Bindings {
    pub(crate) fn c_symbol(&self, id: mir::ExternFunctionId) -> StorageResult<CRef> {
        self.externs
            .get(&id)
            .map(|entry| entry.0)
            .ok_or(Invalid("unbound external C function"))
    }

    pub(super) fn c_signatures(
        &self,
        plans: &CallPlans,
    ) -> StorageResult<std::collections::BTreeMap<CRef, std::sync::Arc<CallAbi>>> {
        self.externs
            .values()
            .map(|&(symbol, request)| {
                Ok((
                    symbol,
                    plans
                        .get(request)
                        .cloned()
                        .ok_or(Invalid("missing C call plan"))?,
                ))
            })
            .collect()
    }

    pub(crate) fn definition(
        &self,
        plans: &CallPlans,
        body: BodyId,
    ) -> StorageResult<std::sync::Arc<CallAbi>> {
        plans
            .get(self.definitions[&body])
            .cloned()
            .ok_or(Invalid("missing Wasm function signature"))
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
        plans
            .get(*id)
            .cloned()
            .ok_or(Invalid("missing Wasm dispatch plan"))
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
    for (id, ext) in module.extern_functions.iter() {
        if !matches!(ext.abi, mir::ExternAbi::C(_)) {
            continue;
        }
        let contract = native
            .contract(ext.source_contract.id())
            .ok_or(Invalid("missing C contract"))?;
        let scalar =
            |ty| crate::externs::c_scalar_type(module, ty).ok_or(Invalid("invalid Wasm C scalar"));
        let signature = lir::CFunctionType {
            params: ext
                .params
                .iter()
                .map(scalar)
                .collect::<StorageResult<_>>()?,
            return_type: match ext.result.native_type() {
                mir::Type::Unit => lir::CReturnType::Void,
                ty => lir::CReturnType::Value(Box::new(scalar(ty)?)),
            },
        };
        let signature = crate::abi::prepare::c_request(&signature, |shape| Ok(bind(shape)))?;
        let request = planning.requests.alloc(CallRequest::C {
            name: ext.native_symbol.clone(),
            signature,
        });
        bindings
            .externs
            .insert(id, (contract.symbol_id().into(), request));
    }
    Ok((planning, bindings))
}
