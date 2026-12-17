//! Project source values before erasing them to a target carrier.

use super::*;
use lir::{FunctionValueMode, ScalarRepresentationKindV1 as Scalar, ValueShape};

pub(crate) fn signatures(module: &mir::Module) -> Arena<lir::ValueSignature> {
    module
        .function_types
        .values()
        .map(|signature| {
            let shape = |ty| value_shape(module, ty);
            lir::ValueSignature {
                receiver: signature.receiver.as_ref().map(shape),
                parameters: signature.parameter_types.iter().map(shape).collect(),
                result: shape(&signature.return_type),
                is_suspend: signature.is_suspend,
            }
        })
        .collect()
}

pub(crate) fn value_shape(module: &mir::Module, ty: &mir::Type) -> ValueShape {
    let function = |id: mir::FunctionTypeId, mode| ValueShape::Function {
        signature: lir::ValueSignatureId::from_raw(id.into_raw()),
        mode,
    };
    match ty {
        mir::Type::Unit => ValueShape::Unit,
        mir::Type::Boolean => ValueShape::Scalar(Scalar::Boolean),
        mir::Type::Integer(kind) => ValueShape::Scalar(Scalar::Integer(integer_kind(*kind))),
        mir::Type::MachineScalar(kind) => ValueShape::MachineScalar(machine_scalar_kind(*kind)),
        mir::Type::Context(storage) => ValueShape::Context(*storage),
        mir::Type::Any => ValueShape::Any,
        mir::Type::String => ValueShape::String,
        mir::Type::Class(_) => ValueShape::Class(exact_type_record(module, ty).id()),
        mir::Type::Interface(_) => ValueShape::Interface(exact_type_record(module, ty).id()),
        mir::Type::Ptr(pointee) => ValueShape::Pointer(Box::new(value_shape(module, pointee))),
        mir::Type::Function(id) => function(*id, FunctionValueMode::Closure),
        mir::Type::FunPtr(id) => function(
            *id,
            FunctionValueMode::Static(lir::CAbiCallMode::NativeSafe),
        ),
        mir::Type::GcLeafFunPtr(id) => {
            function(*id, FunctionValueMode::Static(lir::CAbiCallMode::GcLeaf))
        }
        mir::Type::Struct(id) => match module.structs[*id].representation {
            mir::StructRepresentation::Intrinsic(mir::IntrinsicStructRepresentation::Char) => {
                ValueShape::Scalar(Scalar::Char)
            }
            mir::StructRepresentation::Intrinsic(mir::IntrinsicStructRepresentation::Float(
                kind,
            )) => ValueShape::Scalar(Scalar::Float(kind)),
            _ => ValueShape::Struct(struct_def_id(*id)),
        },
        mir::Type::Tuple(elements) => {
            ValueShape::Tuple(elements.iter().map(|ty| value_shape(module, ty)).collect())
        }
        mir::Type::Enum(id, _) => match module.enums[*id].representation.integer_kind() {
            Some(kind) => ValueShape::IntegralEnum(enum_def_id(*id), integer_kind(kind)),
            None => ValueShape::Enum(enum_def_id(*id)),
        },
    }
}

pub(crate) fn lir_type(module: &mir::Module, ty: &mir::Type) -> lir::LirType {
    value_shape(module, ty).native_type()
}
