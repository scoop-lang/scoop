use super::*;
use crate::abi::logical::{self, DynamicCall, Signature};

type DynamicRequests = (
    HashMap<DynamicCall, lir::ScoopAbiRequestId>,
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
    let mut calls = HashMap::new();
    let mut native_pointers = HashMap::new();
    for function in module
        .functions
        .values()
        .chain(module.release_hooks.values().map(|hook| &hook.code))
    {
        for call in logical::dynamic_calls(module, function) {
            match call {
                DynamicCall::Virtual(_) => continue, // Direct plan of the bound method.
                DynamicCall::Pointer(id, _) => {
                    if let std::collections::hash_map::Entry::Vacant(entry) =
                        native_pointers.entry(id)
                    {
                        let signature = crate::externs::c_function_type(module, structs, enums, id);
                        entry.insert(builder.c(&signature)?);
                    }
                }
                _ => {
                    if let std::collections::hash_map::Entry::Vacant(entry) = calls.entry(call) {
                        let signature = entry.key().signature(module, |id| {
                            let signature = external[external_map[&id]]
                                .canonical_signature()
                                .signature();
                            let resolve = |exact| {
                                let ty = crate::external_callables::physical_type(module, exact)
                                    .expect("external binding resolved the canonical signature");
                                value_shape(module, &ty)
                            };
                            Ok(Signature {
                                parameters: signature
                                    .receiver()
                                    .into_option()
                                    .into_iter()
                                    .chain(signature.parameters().iter().copied())
                                    .map(resolve)
                                    .collect(),
                                result: resolve(signature.result()),
                            })
                        })?;
                        entry.insert(builder.bound_scoop(signature)?);
                    }
                }
            }
        }
    }
    Ok((calls, native_pointers))
}
