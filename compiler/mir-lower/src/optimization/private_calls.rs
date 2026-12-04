//! Consumer-local Strong entries for direct calls with projected value signatures.
use super::{field_readers, inline, mir};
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

pub(super) fn source(
    module: &mir::Module,
    callee: mir::Callee,
) -> Option<scoop_identity::CallableMaterialization> {
    field_readers::source_function(module, callee).or_else(|| match callee {
        mir::Callee::User(id)
            if matches!(
                module.meta.callable_signature_subject(id),
                Some(mir::CallableSignatureSubject::Odr(_))
            ) =>
        {
            inline::owner(module, id)
        }
        _ => None,
    })
}

pub(super) fn create(
    module: &mut mir::Module,
    body: mir::Function,
    original: scoop_identity::CallableMaterialization,
    inliner: &mut inline::Session,
    registry: &mut LocalValueRegistry,
) -> Option<mir::FunctionId> {
    let exact = |ty: &mir::Type| {
        module
            .meta
            .source_exact_types
            .get(ty)
            .map(|e| e.identity_record().id())
    };
    let params = body
        .params
        .iter()
        .map(|p| exact(&p.ty))
        .collect::<Option<Vec<_>>>()?;
    let signature = ExactCallableSignature::new(
        scoop_identity::Effect::Ordinary,
        None,
        params,
        exact(&body.return_ty)?,
    );
    let key = GeneratedCallableKey::ValueSpecialization {
        cone: module.cone,
        function: original,
        signature: signature.clone(),
    };
    let worker = module.functions.alloc(body);
    register(module, worker, key, signature, registry);
    inliner.register_reader(module, worker);
    Some(worker)
}

pub(super) fn intern_structural(
    exact: &mut mir::SourceExactTypeIdentities,
    ty: mir::Type,
    key: scoop_identity::ExactTypeKey,
) -> scoop_identity::PersistentExactTypeId {
    let record = mir::SourceExactTypeRecord::from_key(key)
        .expect("a concrete structural value type is encodable");
    let id = record.id();
    let entry =
        mir::SourceExactTypeIdentity::checked(ty, record, mir::SourceExactTypeOrigin::Structural)
            .expect("a synthesized pointer or tuple is structural");
    exact
        .insert_synthesized(entry)
        .expect("a new structural value type has a unique exact identity");
    id
}
