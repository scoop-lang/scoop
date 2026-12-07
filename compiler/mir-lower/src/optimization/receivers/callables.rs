//! Resolve a measured callback body through the exact function view of its site.

use super::{Action, ActualType, InterfaceTargets, dispatch, mir};
use scoop_identity::{CallableDefinitionOwner, RuntimeTypeId};
use scoop_profile::{BodyId, ClosureTarget, TargetCounts};
use std::collections::BTreeMap;

pub(super) fn view(call: &mir::Call) -> Option<mir::FunctionTypeId> {
    match call.target {
        mir::CallTarget::Closure { function_type, .. }
        | mir::CallTarget::FunctionBridge { function_type, .. } => Some(function_type),
        _ => None,
    }
}

pub(super) fn signature(module: &mir::Module, view: mir::FunctionTypeId) -> Option<u64> {
    let exact = module
        .meta
        .source_exact_types
        .get(&mir::Type::Function(view))?;
    Some(
        RuntimeTypeId::derive(exact.identity_record().id())
            .ok()?
            .get(),
    )
}

#[derive(Default)]
pub(super) struct Targets {
    pub map: Vec<ClosureTarget>,
    classes: BTreeMap<(mir::FunctionTypeId, BodyId), Option<mir::ClosureClassId>>,
}

impl Targets {
    pub fn collect(module: &mir::Module) -> Self {
        let mut result = Self::default();
        for (id, class) in module.closure_classes.iter() {
            let Some(exact) = module
                .meta
                .generated_exact_types
                .get(mir::GeneratedExactTypeLocation::Closure(id))
            else {
                continue;
            };
            let closure = RuntimeTypeId::derive(exact.exact_record().id())
                .expect("generated closure runtime type")
                .get();
            let invoke = module.closure_invoke_functions[class.invoke].function;
            let views = std::iter::once((class.function_type, invoke)).chain(
                class
                    .bridges
                    .iter()
                    .map(|bridge| (bridge.target, bridge.function)),
            );
            for (view, function) in views {
                let Some(signature) = signature(module, view) else {
                    continue;
                };
                let Some(subject) = module.meta.callable_signature_subject(function) else {
                    continue;
                };
                let Ok(owner) = CallableDefinitionOwner::try_from(subject) else {
                    continue;
                };
                let body = BodyId::from_key(&owner.body_key());
                result.map.push(ClosureTarget {
                    signature,
                    closure,
                    body,
                });
                result
                    .classes
                    .entry((view, body))
                    .and_modify(|entry| {
                        if *entry != Some(id) {
                            *entry = None;
                        }
                    })
                    .or_insert(Some(id));
            }
        }
        result
    }

    pub fn promotion(
        &self,
        counts: &TargetCounts,
        module: &mir::Module,
        selected: &mir::SelectedExternalMirSet,
        dispatch_targets: &InterfaceTargets,
        call: &mir::Call,
        result: &mir::Type,
    ) -> Option<(Action, BodyId)> {
        let (&body, &hits) = counts.bodies.iter().max_by_key(|(_, n)| *n)?;
        let total = u128::from(counts.unmapped)
            + counts.bodies.values().map(|&n| u128::from(n)).sum::<u128>();
        let hits = u128::from(hits);
        if hits < 32 || hits < total - total / 10 {
            return None;
        }
        let class = self.classes.get(&(view(call)?, body)).copied().flatten()?;
        let (target, receiver_ty, unbox) = dispatch::resolve(
            module,
            selected,
            dispatch_targets,
            call,
            result,
            ActualType::Closure(class),
        )?;
        Some((
            Action::Promote {
                weights: crate::optimization::branch_weights::scaled([hits, total - hits])?,
                class: mir::GuardedClass::Closure(class),
                target,
                receiver_ty,
                unbox,
            },
            body,
        ))
    }
}
