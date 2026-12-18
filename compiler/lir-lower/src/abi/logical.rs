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
    fn new(module: &mir::Module, callee: mir::DispatchCallee) -> Self {
        match callee {
            mir::DispatchCallee::User(id) => Self::Local(id),
            mir::DispatchCallee::Monomorphized(id) => {
                Self::Local(module.meta.instances[id].function)
            }
            mir::DispatchCallee::External(id) => Self::External(id),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct FunctionExecution {
    function_type: mir::FunctionTypeId,
    hidden_parameters: Vec<lir::ValueShape>,
    result: lir::ValueShape,
}

impl FunctionExecution {
    fn new(
        module: &mir::Module,
        function_type: mir::FunctionTypeId,
        arguments: &[mir::Expr],
        result: &mir::Type,
    ) -> Self {
        let signature = &module.function_types[function_type];
        Self {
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
    Pointer(mir::FunctionTypeId),
}

/// A call site retains its route to the implementation. Only facts that
/// affect the signature participate in the ABI request key.
#[derive(Clone, Copy)]
pub(crate) enum Dispatch<'e> {
    Virtual {
        method: MethodCallable,
        owner: &'e mir::Type,
        slot: u32,
    },
    Interface {
        method: MethodCallable,
        interface: mir::InterfaceId,
        slot: u32,
    },
    Closure(mir::FunctionTypeId),
    Bridge(mir::FunctionTypeId),
    Pointer(mir::FunctionTypeId, scoop_identity::CAbiCallMode),
}

impl<'e> Dispatch<'e> {
    pub fn bind(
        module: &mir::Module,
        target: &'e mir::CallTarget,
    ) -> Option<(Self, &'e mir::Expr)> {
        use mir::CallTarget as Target;
        let (site, receiver) = match target {
            Target::Direct(_) => return None,
            Target::Virtual {
                callee,
                slot,
                receiver,
            } => (
                Self::Virtual {
                    method: MethodCallable::new(module, *callee),
                    owner: &receiver.ty,
                    slot: *slot,
                },
                receiver,
            ),
            Target::Interface {
                callee,
                interface,
                slot,
                receiver,
            } => (
                Self::Interface {
                    method: MethodCallable::new(module, *callee),
                    interface: *interface,
                    slot: *slot,
                },
                receiver,
            ),
            Target::NativePointer {
                function_type,
                call_mode,
                receiver,
            } => (Self::Pointer(*function_type, *call_mode), receiver),
            Target::Closure {
                function_type,
                receiver,
            } => (Self::Closure(*function_type), receiver),
            Target::FunctionBridge {
                function_type,
                receiver,
            } => (Self::Bridge(*function_type), receiver),
        };
        Some((site, receiver))
    }

    pub fn request(
        self,
        module: &mir::Module,
        args: &[mir::Expr],
        result: &mir::Type,
    ) -> DynamicCall {
        match self {
            Self::Virtual { method, .. } => DynamicCall::Virtual(method),
            Self::Interface { method, .. } => DynamicCall::Interface(method),
            Self::Pointer(id, _) => DynamicCall::Pointer(id),
            Self::Closure(id) | Self::Bridge(id) => {
                DynamicCall::Function(FunctionExecution::new(module, id, args, result))
            }
        }
    }
}

impl DynamicCall {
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
            Self::Pointer(id) => {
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
            let call = effect.call();
            let (site, _) = Dispatch::bind(module, &call.target)?;
            Some(site.request(module, &call.args, result))
        })
}
