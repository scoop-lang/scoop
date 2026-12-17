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
    let components = components(ty).map_err(Error::InvalidSignature)?;
    let conversion = match shape {
        lir::ValueShape::Integer(kind) => conversion(*kind),
        _ => Conversion::Identity,
    };
    Ok(ValuePlan {
        components,
        conversion,
    })
}

pub(super) fn conversion(kind: lir::IntegerKind) -> Conversion {
    use lir::{IntegerSignedness::*, IntegerWidth::*};
    match (kind.width(), kind.signedness()) {
        (W8, Signed) => Conversion::SignExtend8,
        (W16, Signed) => Conversion::SignExtend16,
        (W8, Unsigned) => Conversion::ZeroExtend8,
        (W16, Unsigned) => Conversion::ZeroExtend16,
        (W32 | W64, _) => Conversion::Identity,
    }
}
