use super::*;

// V8 and JavaScriptCore limit both physical vectors independently. This
// applies after expansion, including hidden arguments and elided ZSTs.
const ENGINE_VECTOR_LIMIT: usize = 1000;

pub fn plan(input: &PlanningInput) -> Result<CallPlans, Error> {
    let mut plans = CallPlans::default();
    let mut values = la_arena::ArenaMap::default();
    for (id, value) in input.values.iter() {
        values.insert(
            id,
            ValuePlan::new(input.target.layout, value).map_err(Error::InvalidSignature)?,
        );
    }
    let value = |id: lir::AbiPlanningValueId<lir::LirType>| &values[id];
    for (id, request) in input.requests.iter() {
        let parameters = request
            .parameters
            .iter()
            .map(|&id| value(id).components.len())
            .sum();
        let result = value(request.result);
        check_limit(&request.name, "parameters", parameters)?;
        check_limit(&request.name, "results", result.components.len())?;
        plans.insert(
            id,
            std::sync::Arc::new(CallAbi {
                parameters: request
                    .parameters
                    .iter()
                    .map(|&id| value(id).clone())
                    .collect(),
                result: result.clone(),
            }),
        );
    }
    Ok(plans)
}

fn check_limit(name: &str, vector: &'static str, actual: usize) -> Result<(), Error> {
    if actual > ENGINE_VECTOR_LIMIT {
        return Err(Error::SignatureLimit {
            name: name.to_owned(),
            vector,
            actual,
            limit: ENGINE_VECTOR_LIMIT,
        });
    }
    Ok(())
}
