//! Logical call binding shared by native and Wasm ABI preparation.
use super::*;
use lir::ValueShape as Shape;

pub(crate) struct Signature {
    pub parameters: Vec<Shape>,
    pub result: Shape,
}

impl Signature {
    pub fn new<'a>(
        module: &mir::Module,
        parameters: impl IntoIterator<Item = &'a mir::Type>,
        result: &mir::Type,
    ) -> Self {
        Self {
            parameters: parameters
                .into_iter()
                .map(|ty| value_shape(module, ty))
                .collect(),
            result: value_shape(module, result),
        }
    }

    pub fn definition(module: &mir::Module, function: &mir::Function) -> Self {
        Self::new(
            module,
            function.params.iter().map(|p| &p.ty),
            &function.return_ty,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum MethodCallable {
    Local(mir::FunctionId),
    External(mir::ExternalCallableUseId),
}

impl MethodCallable {
    pub(crate) fn new(module: &mir::Module, callee: mir::DispatchCallee) -> Self {
        match callee {
            mir::DispatchCallee::User(id) => Self::Local(id),
            mir::DispatchCallee::Monomorphized(id) => {
                Self::Local(module.meta.instances[id].function)
            }
            mir::DispatchCallee::External(id) => Self::External(id),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum FunctionDispatch {
    Closure,
    Bridge,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct FunctionExecution {
    dispatch: FunctionDispatch,
    function_type: mir::FunctionTypeId,
    hidden_parameters: Vec<lir::ValueShape>,
    result: lir::ValueShape,
}

impl FunctionExecution {
    pub(crate) fn new(
        module: &mir::Module,
        dispatch: FunctionDispatch,
        function_type: mir::FunctionTypeId,
        arguments: &[mir::Expr],
        result: &mir::Type,
    ) -> Self {
        let signature = &module.function_types[function_type];
        Self {
            dispatch,
            function_type,
            hidden_parameters: arguments
                .iter()
                .skip(signature.arity())
                .map(|arg| value_shape(module, &arg.ty))
                .collect(),
            // A suspend call's concrete continuation and result are already
            // bound by coroutine lowering. Ordinary calls use the declaration.
            result: value_shape(
                module,
                if signature.is_suspend {
                    result
                } else {
                    &signature.return_type
                },
            ),
        }
    }

    fn parameters(&self, module: &mir::Module) -> Vec<lir::ValueShape> {
        std::iter::once(lir::ValueShape::Any)
            .chain(
                module.function_types[self.function_type]
                    .parameters()
                    .map(|ty| value_shape(module, ty)),
            )
            .chain(self.hidden_parameters.iter().cloned())
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum DynamicCall {
    Virtual(MethodCallable),
    Interface(MethodCallable),
    Function(FunctionExecution),
    Pointer(mir::FunctionTypeId, scoop_identity::CAbiCallMode),
}

impl DynamicCall {
    pub fn bind(module: &mir::Module, call: &mir::Call, result: &mir::Type) -> Option<Self> {
        use mir::CallTarget as Target;
        let execution = |dispatch, id| {
            Self::Function(FunctionExecution::new(
                module, dispatch, id, &call.args, result,
            ))
        };
        Some(match call.target {
            Target::Direct(_) => return None,
            Target::NativePointer {
                function_type,
                call_mode,
                ..
            } => Self::Pointer(function_type, call_mode),
            Target::Interface { callee, .. } => {
                Self::Interface(MethodCallable::new(module, callee))
            }
            Target::Virtual { callee, .. } => Self::Virtual(MethodCallable::new(module, callee)),
            Target::Closure { function_type, .. } => {
                execution(FunctionDispatch::Closure, function_type)
            }
            Target::FunctionBridge { function_type, .. } => {
                execution(FunctionDispatch::Bridge, function_type)
            }
        })
    }

    pub fn signature(
        &self,
        module: &mir::Module,
        external: impl FnOnce(mir::ExternalCallableUseId) -> StorageResult<Signature>,
    ) -> StorageResult<Signature> {
        Ok(match self {
            Self::Virtual(method) | Self::Interface(method) => {
                let mut signature = match method {
                    MethodCallable::Local(id) => {
                        Signature::definition(module, &module.functions[*id])
                    }
                    MethodCallable::External(id) => external(*id)?,
                };
                if matches!(self, Self::Interface(_)) {
                    *signature.parameters.first_mut().ok_or(
                        crate::StorageLoweringError::InvalidRepresentation(
                            "interface method without a receiver",
                        ),
                    )? = Shape::Any;
                }
                signature
            }
            Self::Function(key) => Signature {
                parameters: key.parameters(module),
                result: key.result.clone(),
            },
            Self::Pointer(id, _) => {
                let ty = &module.function_types[*id];
                Signature::new(module, ty.parameters(), &ty.return_type)
            }
        })
    }
}

pub(crate) fn dynamic_calls<'a>(
    module: &'a mir::Module,
    function: &'a mir::Function,
) -> impl Iterator<Item = DynamicCall> + 'a {
    function
        .body
        .blocks
        .values()
        .flat_map(|block| &block.statements)
        .filter_map(|statement| {
            let mir::StatementKind::Call(effect) = &statement.kind else {
                return None;
            };
            let result = match effect {
                mir::CallEffect::Unit(_) => &mir::Type::Unit,
                mir::CallEffect::Value { destination, .. } => {
                    &function.body.locals[*destination].ty
                }
            };
            DynamicCall::bind(module, effect.call(), result)
        })
}
