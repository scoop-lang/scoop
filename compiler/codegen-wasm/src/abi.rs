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
    use lir::{IntegerWidth::*, ValueShape as V};
    let mut conversion = Conversion::Identity;
    let components = match shape {
        V::Unit => Vec::new(),
        V::Boolean | V::Char => vec![Component::I32],
        V::Integer(kind) => {
            conversion = self::conversion(*kind);
            vec![if kind.width() == W64 {
                Component::I64
            } else {
                Component::I32
            }]
        }
        V::MachineScalar(_) => vec![Component::I64],
        V::Float(lir::FloatKind::F32) => vec![Component::F32],
        V::Float(lir::FloatKind::F64) => vec![Component::F64],
        V::Class(exact) => vec![Component::Ref(HeapRef {
            heap: *input
                .heap
                .get(exact)
                .ok_or(Error::MissingHeapType(*exact))?,
            nullable: false,
        })],
        V::Pointer(_) => vec![address(input.target.layout.data_pointer)],
        V::Function {
            mode: lir::FunctionValueMode::Static(_),
            ..
        } => vec![address(input.target.layout.code_pointer)],
        V::Tuple(fields) => {
            let mut components = Vec::new();
            for field in fields {
                components.extend(value(input, field)?.components);
            }
            components
        }
        _ => {
            return Err(Error::InvalidSignature(
                "missing component projection for a logical value",
            ));
        }
    };
    Ok(ValuePlan {
        components,
        conversion,
    })
}

fn address(domain: lir::PointerRepresentation) -> Component {
    match domain.carrier() {
        lir::InternalPointerCarrier::BitPreservingU32 => Component::I32,
        lir::InternalPointerCarrier::BitPreservingU64 => Component::I64,
    }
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
