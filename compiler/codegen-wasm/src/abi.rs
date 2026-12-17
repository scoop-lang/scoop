use super::*;

pub fn plan(input: &PlanningInput) -> Result<CallPlans, Error> {
    input
        .signatures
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

fn value(input: &PlanningInput, shape: &lir::ValueShape) -> Result<ValuePlan, Error> {
    let ty = input.types.get(shape).ok_or(Error::InvalidSignature(
        "missing logical parameter representation",
    ))?;
    let integer = match shape {
        lir::ValueShape::Integer(kind) => Some(*kind),
        _ => None,
    };
    ValuePlan::new(ty, integer).map_err(Error::InvalidSignature)
}
