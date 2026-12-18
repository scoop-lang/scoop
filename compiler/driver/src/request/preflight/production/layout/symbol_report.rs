//! Function-level attribution from the identities already loaded by compilation.

use scoop_hir::CanonicalHirFoundation;
use scoop_identity::{
    CallableBodyKeyKind, CallableDefinitionOwner, CallableTemplateOwner, ConeIdentity,
    MangledSymbol, PersistentCallableBodyId, PersistentSymbolKey, ValidatedIdentityGraph,
};
use scoop_lir::{ConeLirFoundation, wasm};
use scoop_mir::{CallableSignatureSubject, CanonicalMirFoundation};
use scoop_slib::PhysicalImportsReplayedCrossConeLayoutSections;
use serde_json::{Value, json};

use super::identities;
mod sources;

pub(super) fn render(
    sample_functions: &[scoop_profile::SampleFunction],
    mir: &CanonicalMirFoundation,
    lir: &ConeLirFoundation,
    hir: &CanonicalHirFoundation,
    graph: &ValidatedIdentityGraph,
    dependencies: &[&PhysicalImportsReplayedCrossConeLayoutSections],
) -> String {
    let foundations = std::iter::once(hir)
        .chain(
            dependencies
                .iter()
                .map(|dependency| dependency.hir_foundation()),
        )
        .collect::<Vec<_>>();
    let mut symbols = cone(mir, lir, graph, &foundations);
    for dependency in dependencies {
        symbols.extend(cone(
            dependency.mir_foundation(),
            dependency.lir_foundation(),
            dependency.identity_graph(),
            &foundations,
        ));
    }
    report(lir.producer(), sample_functions, symbols)
}

pub(super) fn wasm(
    sample_functions: &[scoop_profile::SampleFunction],
    mir: &CanonicalMirFoundation,
    members: &wasm::Members,
    graph: &ValidatedIdentityGraph,
    foundations: &[&CanonicalHirFoundation],
    dependencies: &scoop_slib::WasmDependencies,
) -> String {
    let mut symbols = Vec::new();
    for (producer, interface, mir, graph) in
        std::iter::once((members.cone, &members.interface, mir, graph)).chain(
            dependencies
                .symbol_sources()
                .map(|(library, mir, graph)| (library.provider, &library.interface, mir, graph)),
        )
    {
        for record in mir.callable_signatures() {
            let Ok(owner) = CallableDefinitionOwner::try_from(record.subject()) else {
                continue;
            };
            let id = PersistentCallableBodyId::from_key(&owner.body_key())
                .expect("validated definition identity");
            if interface.definitions.contains_key(&id.into()) {
                symbols.push(symbol(
                    producer,
                    id,
                    "callable",
                    Some(record.subject()),
                    mir,
                    graph,
                    foundations,
                ));
            }
        }
    }
    report(members.cone, sample_functions, symbols)
}

fn report(
    producer: ConeIdentity,
    sample_functions: &[scoop_profile::SampleFunction],
    mut symbols: Vec<Value>,
) -> String {
    symbols.sort_by(|left, right| {
        (left["symbol"].as_str(), left["producer"].as_str())
            .cmp(&(right["symbol"].as_str(), right["producer"].as_str()))
    });
    let mut output = serde_json::to_string_pretty(&json!({
        "schema": 1, "cone": producer.to_string(), "symbols": symbols, "sample_functions": sample_functions,
    }))
    .expect("symbol observations are JSON data");
    output.push('\n');
    output
}

fn cone(
    mir: &CanonicalMirFoundation,
    lir: &ConeLirFoundation,
    graph: &ValidatedIdentityGraph,
    foundations: &[&CanonicalHirFoundation],
) -> Vec<Value> {
    lir.callable_bodies()
        .iter()
        .map(|body| {
            let (role, subject) = match body.key().kind() {
                CallableBodyKeyKind::Strong(owner) => (
                    "callable",
                    Some(CallableSignatureSubject::Strong(owner.callable_owner())),
                ),
                CallableBodyKeyKind::Odr(member) => {
                    ("callable", Some(CallableSignatureSubject::Odr(member)))
                }
                CallableBodyKeyKind::RootGateway { .. } => ("root-gateway", None),
                CallableBodyKeyKind::NativeAppGateway { .. } => ("native-app-gateway", None),
                CallableBodyKeyKind::InitializationStartupGateway(_) => {
                    ("initialization-gateway", None)
                }
                CallableBodyKeyKind::ReleaseHook { .. } => ("release-hook", None),
            };
            symbol(
                lir.producer(),
                body.id(),
                role,
                subject,
                mir,
                graph,
                foundations,
            )
        })
        .collect()
}

fn symbol(
    producer: ConeIdentity,
    body: PersistentCallableBodyId,
    role: &str,
    subject: Option<CallableSignatureSubject>,
    mir: &CanonicalMirFoundation,
    graph: &ValidatedIdentityGraph,
    foundations: &[&CanonicalHirFoundation],
) -> Value {
    let (template, application) = subject
        .map(|subject| sources::template(subject, graph))
        .unwrap_or_default();
    let role = template
        .and_then(|template| sources::generated_role(template, graph))
        .unwrap_or(role);
    let name = template.and_then(|template| callable_name(foundations, template));
    json!({
        "symbol": MangledSymbol::from_key(&PersistentSymbolKey::CallableBody(body)).as_str(),
        "body": body.to_string(), "producer": producer.to_string(),
        "role": role, "name": name,
        "implementation": subject.map(identities::implementation),
        "template": template.map(identities::template),
        "application": application.map(|id| id.to_string()),
        "signature": subject.and_then(|subject| mir.callable_signature(subject))
            .map(|record| identities::signature(record.signature())),
        "declaration": template.and_then(|template| identities::origin(foundations, template)),
    })
}

fn callable_name(
    foundations: &[&CanonicalHirFoundation],
    template: CallableTemplateOwner,
) -> Option<String> {
    foundations
        .iter()
        .find_map(|foundation| foundation.callable_names(template))
        .map(|names| {
            if names.type_name.is_empty() {
                names.function
            } else {
                format!("{}.{}", names.type_name, names.function)
            }
        })
}
