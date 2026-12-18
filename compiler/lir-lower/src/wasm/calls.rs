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
        let result = ext.result.native_type();
        let signature = crate::abi::prepare::c_request(
            &ext.params,
            (result != &mir::Type::Unit).then_some(result),
            |ty| Ok(c_input(module, ty, &mut bind)),
        )?;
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
