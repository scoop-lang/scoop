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
        let (name, plan) = match request {
            CallRequest::Scoop {
                name,
                parameters,
                result,
            } => (
                name,
                CallPlan::Scoop(std::sync::Arc::new(CallAbi {
                    parameters: parameters.iter().map(|&id| value(id).clone()).collect(),
                    result: value(*result).clone(),
                })),
            ),
            CallRequest::C { name, signature } => (
                name,
                CallPlan::C(std::sync::Arc::new(c_plan(input, signature, &values)?)),
            ),
        };
        let abi = plan.abi();
        check_limit(
            name,
            "parameters",
            abi.parameters.iter().map(|v| v.components.len()).sum(),
        )?;
        check_limit(name, "results", abi.result.components.len())?;
        plans.insert(id, plan);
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

fn c_plan(
    input: &PlanningInput,
    request: &lir::CAbiRequest<CValueInput>,
    values: &la_arena::ArenaMap<lir::AbiPlanningValueId<lir::LirType>, ValuePlan>,
) -> Result<CCallPlan, Error> {
    let data = input.target.layout;
    let mut cursor = lir::StorageLayoutCursorV1::new(data, lir::StoragePlacementPolicyV1::Ordinary)
        .map_err(|_| Error::IndexOverflow)?;
    let empty = || ValuePlan {
        components: Vec::new(),
        conversion: Conversion::Identity,
    };
    let pointer = || ValuePlan {
        components: vec![Component::I32],
        conversion: Conversion::Identity,
    };
    let mut classify = |v: &CValueInput| -> Result<(ValuePlan, CTransfer), Error> {
        let storage = &input.values[v.value].storage;
        let layout = |ty| {
            LinearLayout::project(data, ty)
                .map_err(|_| Error::IndexOverflow)?
                .ok_or(Error::InvalidSignature("C ABI requires a linear value"))
        };
        let wrapped = matches!(storage, lir::LirType::WasmRecord(_));
        if let Some(leaf) = v.leaf
            && (!wrapped
                || layout(storage)?.geometry == layout(&input.values[leaf].storage)?.geometry)
        {
            let scalar = &values[leaf];
            let transform = match scalar.components.as_slice() {
                [Component::F32] if wrapped => CTransfer::FloatBits,
                [Component::F64] if wrapped => CTransfer::DoubleBits,
                [Component::I32] if matches!(input.values[leaf].storage, lir::LirType::I1) => {
                    CTransfer::Boolean
                }
                [Component::I32 | Component::I64 | Component::F32 | Component::F64] => {
                    CTransfer::Scalar(scalar.conversion)
                }
                _ => return Err(Error::InvalidSignature("invalid C scalar")),
            };
            return Ok((scalar.clone(), transform));
        }
        let layout = layout(storage)?;
        let placement = cursor
            .push(layout.geometry)
            .map_err(|_| Error::IndexOverflow)?;
        Ok((
            pointer(),
            CTransfer::Indirect {
                offset: placement
                    .offset()
                    .try_into()
                    .map_err(|_| Error::IndexOverflow)?,
                fields: layout.fields,
            },
        ))
    };
    let mut physical = Vec::new();
    let (result, transfer) = match &request.result {
        lir::LogicalCAbiResult::Void => (empty(), None),
        lir::LogicalCAbiResult::Value(v) => {
            let (ty, transfer) = classify(v)?;
            let result = if matches!(transfer, CTransfer::Indirect { .. }) {
                physical.push(ty);
                empty()
            } else {
                ty
            };
            (result, Some(transfer))
        }
    };
    let mut parameters = Vec::new();
    for arg in &request.arguments {
        let (ty, transfer) = classify(arg)?;
        physical.push(ty);
        parameters.push(transfer);
    }
    let frame_size = u32::try_from(cursor.finish().map_err(|_| Error::IndexOverflow)?.size())
        .ok()
        .and_then(|n| n.checked_next_multiple_of(16))
        .ok_or(Error::IndexOverflow)?;
    Ok(CCallPlan {
        abi: CallAbi {
            parameters: physical,
            result,
        },
        result: transfer,
        parameters,
        frame_size,
    })
}
