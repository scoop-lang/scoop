use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum InterfaceCallable {
    Local(mir::FunctionId),
    External(mir::ExternalCallableUseId),
}

impl InterfaceCallable {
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
    result: Option<lir::ValueShape>,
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
            result: if !signature.is_suspend && signature.return_type == mir::Type::Unit {
                None
            } else {
                Some(value_shape(module, result))
            },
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

type DynamicRequests = (
    HashMap<InterfaceCallable, lir::ScoopAbiRequestId>,
    HashMap<FunctionExecution, lir::ScoopAbiRequestId>,
    HashMap<mir::FunctionTypeId, lir::CAbiRequestId>,
);

pub(super) fn prepare(
    builder: &mut SignatureBuilder<'_>,
    module: &mir::Module,
    structs: &lir::StructDefs,
    enums: &lir::EnumDefs,
    external: &la_arena::Arena<lir::ExternalCallable>,
    external_map: &HashMap<mir::ExternalCallableUseId, lir::ExternalCallableId>,
) -> StorageResult<DynamicRequests> {
    let mut interfaces = HashMap::new();
    let mut executions = HashMap::new();
    let mut native_pointers = HashMap::new();
    for function in module
        .functions
        .iter()
        .map(|(_, function)| function)
        .chain(module.release_hooks.iter().map(|(_, hook)| &hook.code))
    {
        for (_, block) in function.body.blocks.iter() {
            for statement in &block.statements {
                let mir::StatementKind::Call(effect) = &statement.kind else {
                    continue;
                };
                let (call, result) = match effect {
                    mir::CallEffect::Unit(call) => (call, &mir::Type::Unit),
                    mir::CallEffect::Value { destination, call } => {
                        (call, &function.body.locals[*destination].ty)
                    }
                };
                let (dispatch, function_type) = match call.target {
                    mir::CallTarget::NativePointer { function_type, .. } => {
                        if let std::collections::hash_map::Entry::Vacant(entry) =
                            native_pointers.entry(function_type)
                        {
                            let signature = crate::externs::c_function_type(
                                module,
                                structs,
                                enums,
                                function_type,
                            );
                            entry.insert(builder.c(&signature)?);
                        }
                        continue;
                    }
                    mir::CallTarget::Interface { callee, .. } => {
                        let key = InterfaceCallable::new(module, callee);
                        if let std::collections::hash_map::Entry::Vacant(entry) =
                            interfaces.entry(key)
                        {
                            let (parameters, result) = match key {
                                InterfaceCallable::Local(id) => {
                                    let function = &module.functions[id];
                                    (
                                        function
                                            .params
                                            .iter()
                                            .map(|p| value_shape(module, &p.ty))
                                            .collect::<Vec<_>>(),
                                        (function.return_ty != mir::Type::Unit)
                                            .then(|| value_shape(module, &function.return_ty)),
                                    )
                                }
                                InterfaceCallable::External(id) => {
                                    let signature = external[external_map[&id]]
                                        .canonical_signature()
                                        .signature();
                                    let resolve = |exact| {
                                        let ty = crate::external_callables::physical_type(
                                            module, exact,
                                        )
                                        .expect(
                                            "external binding resolved the canonical signature",
                                        );
                                        value_shape(module, &ty)
                                    };
                                    let parameters = signature
                                        .receiver()
                                        .into_option()
                                        .into_iter()
                                        .chain(signature.parameters().iter().copied())
                                        .map(resolve)
                                        .collect();
                                    let result = resolve(signature.result());
                                    (
                                        parameters,
                                        (result != lir::ValueShape::Unit).then_some(result),
                                    )
                                }
                            };
                            entry.insert(
                                builder.logical_scoop(
                                    std::iter::once(lir::ValueShape::Any)
                                        .chain(parameters.into_iter().skip(1)),
                                    result,
                                )?,
                            );
                        }
                        continue;
                    }
                    mir::CallTarget::Closure { function_type, .. } => {
                        (FunctionDispatch::Closure, function_type)
                    }
                    mir::CallTarget::FunctionBridge { function_type, .. } => {
                        (FunctionDispatch::Bridge, function_type)
                    }
                    mir::CallTarget::Direct(_) | mir::CallTarget::Virtual { .. } => continue,
                };
                let key =
                    FunctionExecution::new(module, dispatch, function_type, &call.args, result);
                if let std::collections::hash_map::Entry::Vacant(entry) = executions.entry(key) {
                    let key = entry.key();
                    let signature =
                        builder.logical_scoop(key.parameters(module), key.result.clone())?;
                    entry.insert(signature);
                }
            }
        }
    }
    Ok((interfaces, executions, native_pointers))
}
