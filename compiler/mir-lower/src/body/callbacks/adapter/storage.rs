//! The managed closure and snapshot are common. Only the native bridge
//! passes pointers to argument roots and a slot for the caught exception.

use super::*;

pub(super) struct Storage {
    pub(super) params: Vec<mir::Param>,
    pub(super) snapshot: mir::Expr,
    pub(super) result: mir::Expr,
    pub(super) outcome: Outcome,
    pub(super) closure: mir::Expr,
    pub(super) arguments: Vec<mir::Expr>,
}

impl Storage {
    pub(super) fn new(
        core: mir::ConeIdentity,
        managed: mir::FunctionTypeId,
        signature: &mir::FunctionType,
        failure: mir::ForeignCallbackFailureResult,
        abi: mir::ForeignCallbackStorageAbi,
        locals: &mut Arena<mir::Local>,
    ) -> Self {
        let mut params = Vec::new();
        let mut parameter = |name: &str, ty: mir::Type| {
            let local = locals.alloc(mir::Local {
                debug_variable: Default::default(),
                name: name.to_string(),
                ty: ty.clone(),
                mutable: false,
            });
            params.push(mir::Param {
                name: name.to_string(),
                ty: ty.clone(),
                local,
            });
            mir::Expr::local(local, ty)
        };
        let closure = parameter("$closure", mir::Type::Function(managed));
        let snapshot = parameter(
            "$snapshot",
            mir::Type::Context(mir::ContextStorageType::new(
                core,
                mir::ContextStorageRole::Node,
            )),
        );
        let result = parameter(
            "$result",
            mir::Type::Ptr(Box::new(signature.return_type.clone())),
        );
        let (arguments, outcome) = match abi {
            mir::ForeignCallbackStorageAbi::ClosureContextResultRootsThrowableToStatus => {
                let arguments = parameter(
                    "$arguments",
                    mir::Type::Ptr(Box::new(mir::Type::Ptr(Box::new(mir::Type::Unit)))),
                );
                let exception = parameter(
                    "$exception",
                    mir::Type::Ptr(Box::new(mir::Type::Class(failure.throwable()))),
                );
                (
                    native_arguments(arguments, signature),
                    Outcome::Native { exception },
                )
            }
            mir::ForeignCallbackStorageAbi::ClosureContextResultValuesToFailure => {
                let arguments = signature
                    .parameters()
                    .enumerate()
                    .map(|(index, ty)| parameter(&format!("$arg{index}"), ty.clone()))
                    .collect();
                (arguments, Outcome::Managed(failure))
            }
        };
        Self {
            params,
            snapshot,
            result,
            closure,
            outcome,
            arguments,
        }
    }
}

pub(super) enum Outcome {
    Native { exception: mir::Expr },
    Managed(mir::ForeignCallbackFailureResult),
}

impl Outcome {
    pub(super) fn ty(&self) -> mir::Type {
        match self {
            Self::Native { .. } => {
                mir::Type::MachineScalar(mir::MachineScalarKind::ForeignCallbackStatus)
            }
            Self::Managed(result) => {
                mir::Type::Enum(result.enum_id(), vec![mir::Type::Class(result.throwable())])
            }
        }
    }

    pub(super) fn finish(
        &self,
        caught: Option<mir::Expr>,
        statements: &mut Vec<mir::Statement>,
        span: mir::SourceSpan,
    ) -> mir::Terminator {
        let value = match self {
            Self::Native { exception } => {
                // The C output slot is unrooted. Store only after restoring
                // the outer task and return without a safepoint.
                let status = if let Some(value) = caught {
                    statements.push(mir::Statement {
                        debug_origin: Default::default(),
                        span,
                        kind: mir::StatementKind::Expr(store(exception.clone(), value)),
                    });
                    mir::ForeignCallbackStatus::Threw
                } else {
                    mir::ForeignCallbackStatus::Returned
                };
                mir::Expr::machine_scalar(mir::MachineScalarValue::ForeignCallbackStatus(status))
            }
            Self::Managed(result) => mir::Expr::new(
                self.ty(),
                mir::ExprKind::VariantConstruct {
                    variant: if caught.is_some() {
                        result.some_payload().variant()
                    } else {
                        result.none()
                    },
                    fields: caught.into_iter().collect(),
                },
            ),
        };
        mir::Terminator::Return { value }
    }
}

fn native_arguments(arguments: mir::Expr, signature: &mir::FunctionType) -> Vec<mir::Expr> {
    let mut args = Vec::with_capacity(signature.arity());
    let opaque_pointer = mir::Type::Ptr(Box::new(mir::Type::Unit));
    for (index, parameter) in signature.parameters().enumerate() {
        let raw = mir::Expr::new(
            opaque_pointer.clone(),
            mir::ExprKind::PtrLoad {
                pointer: Box::new(arguments.clone()),
                pointee: Box::new(opaque_pointer.clone()),
                offset: Some(Box::new(mir::Expr::machine_scalar(
                    mir::MachineScalarValue::PointerElementOffset(
                        u64::try_from(index).expect("callback argument index fits u64"),
                    ),
                ))),
            },
        );
        args.push(mir::Expr::new(
            parameter.clone(),
            mir::ExprKind::PtrLoad {
                pointer: Box::new(mir::Expr::new(
                    mir::Type::Ptr(Box::new(parameter.clone())),
                    mir::ExprKind::PtrCast {
                        operand: Box::new(raw),
                        pointee: Box::new(parameter.clone()),
                    },
                )),
                pointee: Box::new(parameter.clone()),
                offset: None,
            },
        ));
    }
    args
}
