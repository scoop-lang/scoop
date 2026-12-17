use super::*;

pub fn plan(input: &PlanningInput) -> Result<CallPlans, Error> {
    input
        .bodies
        .iter()
        .map(|(&body, signature)| {
            let parameters = signature
                .receiver
                .iter()
                .chain(&signature.parameters)
                .map(|shape| value(input, shape))
                .collect::<Result<_, _>>()?;
            let result = value(input, &signature.result)?;
            Ok((body, CallAbi { parameters, result }))
        })
        .collect()
}

fn value(
    input: &PlanningInput,
    id: &lir::AbiPlanningValueId<lir::LirType>,
) -> Result<ValuePlan, Error> {
    ValuePlan::new(&input.values[*id]).map_err(Error::InvalidSignature)
}
