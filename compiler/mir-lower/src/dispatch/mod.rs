//! Dynamic-dispatch construction.
//!
//! This module owns concrete vtable/itable assembly, function-type variance
//! bridges, and boxed value adjust thunks. Every semantic target and slot
//! identity has already been fixed by concrete HIR.

use super::*;

mod boxing;
mod class_tables;
mod function_bridges;
mod intrinsics;
mod reference;
mod variance;

fn imported_method_types(
    module: &hir::Module,
    target: &ImportedCallableTarget,
) -> (impl Iterator<Item = hir::TypeId>, hir::TypeId) {
    // Dispatch adapters are built before coroutine lowering adds the hidden
    // continuation and replaces the source result with CoroutineStep.
    let signature = &target.semantic_signature;
    let receiver = signature
        .receiver()
        .into_option()
        .expect("an imported method has a receiver");
    let local_type = |exact| {
        module
            .exact_type_identities
            .type_for_identity(exact)
            .expect("an imported method retains its signature types")
    };
    let parameters = std::iter::once(receiver)
        .chain(signature.parameters().iter().copied())
        .map(local_type);
    (parameters, local_type(signature.result()))
}
