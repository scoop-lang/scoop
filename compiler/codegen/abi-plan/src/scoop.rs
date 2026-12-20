use super::{ProcedureAbi, layout, lir, registers::AbiArgumentRegisters};

fn value(
    input: &lir::AbiPlanningInput,
    id: lir::AbiPlanningValueId,
    position: lir::AbiValuePosition,
    abi: ProcedureAbi,
) -> Result<lir::AbiArgument, lir::ValueBindingError> {
    use lir::{AbiArgument as A, AbiDirectParts, AbiDirectValue, NativeAbiStorage as V};
    Ok(match &input.values[id].storage {
        V::ZeroSized(value) => A::ElidedZst(value.clone()),
        V::Scalar { value, .. } => A::Direct(value.clone().into()),
        V::Interface(value)
            if matches!(
                (abi, position),
                (
                    ProcedureAbi::Win64 | ProcedureAbi::WasmBasic | ProcedureAbi::Aapcs32Vfp,
                    lir::AbiValuePosition::Result
                )
            ) =>
        {
            A::Indirect(value.clone(), super::indirect_passing(abi, value))
        }
        V::Interface(value) => A::Direct(AbiDirectValue::DirectParts(AbiDirectParts::interface(
            input.target,
            value.clone(),
        )?)),
        V::Aggregate { value, .. } | V::IntegerStorage(value) => {
            if let Some(coercion) = layout::coercion(input, id, position, abi) {
                A::Direct(AbiDirectValue::DirectParts(AbiDirectParts::new(
                    value.clone(),
                    coercion,
                )?))
            } else {
                A::Indirect(value.clone(), super::indirect_passing(abi, value))
            }
        }
        V::ScannedAggregate(value) => {
            let passing = match abi {
                ProcedureAbi::Win64 => super::indirect_passing(abi, value),
                _ => lir::IndirectPassing::ByValue {
                    alignment: value.layout().alignment(),
                },
            };
            A::Indirect(value.clone(), passing)
        }
    })
}

pub(super) fn classify(
    input: &lir::AbiPlanningInput,
    request: &lir::ScoopAbiRequest,
    abi: ProcedureAbi,
) -> Result<lir::ScoopAbiSignature, lir::ValueBindingError> {
    let result = match request.result {
        lir::LogicalAbiResult::Void => lir::AbiReturn::UnitVoid,
        lir::LogicalAbiResult::Value(id) => {
            match value(input, id, lir::AbiValuePosition::Result, abi)? {
                lir::AbiArgument::ElidedZst(value) => lir::AbiReturn::ElidedZst(value),
                lir::AbiArgument::Direct(value) => lir::AbiReturn::Direct(value),
                lir::AbiArgument::Indirect(value, _) => lir::AbiReturn::Indirect(value),
            }
        }
    };
    let mut arguments = request
        .arguments
        .iter()
        .map(|&id| value(input, id, lir::AbiValuePosition::Argument, abi))
        .collect::<Result<Vec<_>, _>>()?;
    if let ProcedureAbi::SysvAmd64 = abi {
        let mut registers = AbiArgumentRegisters::sysv(result.is_indirect());
        for (argument, &id) in arguments.iter_mut().zip(&request.arguments) {
            match argument {
                lir::AbiArgument::Direct(lir::AbiDirectValue::Scalar(_)) => {
                    let lir::NativeAbiStorage::Scalar { carrier, .. } = input.values[id].storage
                    else {
                        unreachable!("scalar classification retains its scalar layout input");
                    };
                    registers.scalar(carrier);
                }
                lir::AbiArgument::Direct(lir::AbiDirectValue::DirectParts(parts)) => {
                    if matches!(
                        input.values[id].storage,
                        lir::NativeAbiStorage::Interface(_)
                    ) {
                        for part in parts.parts() {
                            registers.scalar(part.carrier());
                        }
                    } else if !registers.aggregate(parts.coercion()) {
                        *argument = lir::AbiArgument::Indirect(
                            parts.value().clone(),
                            super::indirect_passing(abi, parts.value()),
                        );
                    }
                }
                lir::AbiArgument::ElidedZst(_) | lir::AbiArgument::Indirect(..) => {}
            }
        }
    }
    Ok(lir::ScoopAbiSignature::new(
        arguments,
        result,
        lir::CallingConvention::Cdecl,
    ))
}
