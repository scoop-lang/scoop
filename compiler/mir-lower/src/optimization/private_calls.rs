//! Consumer-local Strong entries for direct calls with projected value signatures.
use super::mir;
use crate::local_values::LocalValueRegistry;
use scoop_identity::{
    CallableOwner, ExactCallableSignature, GeneratedCallableKey, StructuralDefinitionSiteRole,
    SyntheticLocalRole,
};
use std::collections::BTreeSet;

pub(super) fn register(
    module: &mut mir::Module,
    worker: mir::FunctionId,
    key: GeneratedCallableKey,
    signature: ExactCallableSignature,
    registry: &mut LocalValueRegistry,
) {
    let function = &mut module.functions[worker];
    for (_, local) in function.body.locals.iter_mut() {
        local.debug_variable = Default::default();
    }
    let key = mir::GeneratedCallableRecord::from_key(key)
        .expect("a private value callable key is encodable");
    let subject = mir::CallableSignatureSubject::strong(CallableOwner::Generated(key.id()));
    module
        .meta
        .generated_callables
        .insert_new(mir::MirGeneratedCallableIdentity::new(
            worker, &key, subject,
        ));
    module
        .meta
        .callable_signatures
        .insert_new(mir::CallableSignatureRecord::new(subject, signature));
    let owner = scoop_identity::CallableMaterialization::new(
        scoop_identity::CallableTemplateOwner::Generated(key.id()),
        scoop_identity::CallableMaterializationContext::NoSubstitution,
    );
    registry.record_generated_parameters(worker, owner, &function.params, false);
    let parameters: BTreeSet<_> = function.params.iter().map(|p| p.local).collect();
    for (local, _) in function.body.locals.iter() {
        if !parameters.contains(&local) {
            registry.record_generated_local(
                worker,
                local,
                owner,
                StructuralDefinitionSiteRole::SyntheticValue,
                SyntheticLocalRole::Temporary,
            );
        }
    }
    module.top_level.push(worker);
}
