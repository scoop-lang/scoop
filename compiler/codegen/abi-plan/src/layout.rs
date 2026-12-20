//! Read scalar leaves only when the selected ABI can pass the value in registers.

use super::{ProcedureAbi, aggregate, lir};

pub(super) fn coercion(
    input: &lir::AbiPlanningInput,
    id: lir::AbiPlanningValueId,
    position: lir::AbiValuePosition,
    abi: ProcedureAbi,
) -> Option<lir::AbiCoercion> {
    let value = match &input.values[id].storage {
        lir::NativeAbiStorage::Aggregate { value, .. }
        | lir::NativeAbiStorage::IntegerStorage(value) => value,
        _ => return None,
    };
    // AArch64 may use up to four doubles for an HFA. SysV admits two eightbytes.
    let maximum = match abi {
        ProcedureAbi::DarwinAarch64 | ProcedureAbi::Aapcs64 | ProcedureAbi::Aapcs32Vfp => 32,
        ProcedureAbi::WasmBasic => 8,
        ProcedureAbi::SysvAmd64 => 16,
        ProcedureAbi::Win64 => 8,
    };
    if value.layout().size().get() > maximum {
        return None;
    }
    let mut layout = lir::AbiAggregateLayout {
        size: value.layout().size().get(),
        alignment: value.layout().alignment().get(),
        field_alignment: match &input.values[id].storage {
            lir::NativeAbiStorage::Aggregate { fields, .. } => field_alignment(fields),
            _ => value.layout().alignment().get(),
        },
        leaves: Vec::new(),
    };
    if !matches!(abi, ProcedureAbi::Win64) {
        collect(input, id, 0, &mut layout.leaves);
    }
    aggregate::coercion(&layout, abi, position)
}

pub(super) fn field_alignment(fields: &[lir::AbiAggregateField]) -> u64 {
    fields
        .iter()
        .map(|field| field.access_alignment)
        .max()
        .unwrap_or(1)
}

fn collect(
    input: &lir::AbiPlanningInput,
    id: lir::AbiPlanningValueId,
    offset: u64,
    leaves: &mut Vec<lir::AbiScalarLeaf>,
) {
    match &input.values[id].storage {
        lir::NativeAbiStorage::ZeroSized(_) => {}
        lir::NativeAbiStorage::Scalar { value, carrier } => leaves.push(lir::AbiScalarLeaf {
            offset,
            carrier: *carrier,
            alignment: value.layout().alignment().get(),
        }),
        lir::NativeAbiStorage::Aggregate { fields, .. } => {
            for field in fields {
                collect(input, field.value, offset + field.offset, leaves);
            }
        }
        lir::NativeAbiStorage::IntegerStorage(value) => {
            let size = value.layout().size().get();
            for chunk in (0..size).step_by(8) {
                leaves.push(lir::AbiScalarLeaf {
                    offset: offset + chunk,
                    carrier: lir::AbiCarrier::Integer(((size - chunk).min(8) * 8) as u8),
                    alignment: value.layout().alignment().get().min(8),
                });
            }
        }
        lir::NativeAbiStorage::Interface(_) | lir::NativeAbiStorage::ScannedAggregate(_) => {
            unreachable!("only reference-free aggregates enter scalar leaf classification")
        }
    }
}
