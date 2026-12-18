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
        let (name, abi) = match request {
            CallRequest::Scoop {
                name,
                parameters,
                result,
            } => (
                name,
                CallAbi {
                    parameters: parameters.iter().map(|&id| value(id).clone()).collect(),
                    result: value(*result).clone(),
                },
            ),
            CallRequest::C { name, signature } => {
                let scalar = |v: &lir::CAbiValueInput<lir::LirType>| {
                    let plan = value(v.value);
                    if !matches!(
                        plan.components.as_slice(),
                        [Component::I32 | Component::F32 | Component::F64]
                    ) {
                        return Err(Error::InvalidSignature("invalid C scalar"));
                    }
                    Ok(plan.clone())
                };
                (
                    name,
                    CallAbi {
                        parameters: signature
                            .arguments
                            .iter()
                            .map(scalar)
                            .collect::<Result<_, _>>()?,
                        result: match &signature.result {
                            lir::LogicalCAbiResult::Value(v) => scalar(v)?,
                            lir::LogicalCAbiResult::Void => ValuePlan {
                                components: vec![],
                                conversion: Conversion::Identity,
                            },
                        },
                    },
                )
            }
        };
        check_limit(
            name,
            "parameters",
            abi.parameters.iter().map(|v| v.components.len()).sum(),
        )?;
        check_limit(name, "results", abi.result.components.len())?;
        plans.insert(id, std::sync::Arc::new(abi));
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
