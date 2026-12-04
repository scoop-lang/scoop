//! Project retained direct-call results whose consumers never observe the whole value.
use scoop_identity::{
    CallableMaterialization, Effect, ExactCallableSignature, GeneratedCallableKey,
    StructuralDefinitionSiteRole, SyntheticLocalRole,
};
use std::collections::{BTreeMap, HashMap};

use super::{allocation, field_readers, inline, mir, private_calls, snapshots};
use crate::local_values::LocalValueRegistry;

mod projections;
use projections::{Part, Projection};

#[derive(Default)]
struct Uses {
    reads: usize,
    projections: usize,
    field: Option<u32>,
    tag: bool,
    excluded: bool,
}

struct Site {
    caller: mir::FunctionId,
    block: mir::BlockId,
    statement: usize,
    result: mir::LocalId,
    callee: mir::Callee,
    projection: Projection,
}

fn sites(
    module: &mir::Module,
    caller: mir::FunctionId,
    out: &mut BTreeMap<CallableMaterialization, Vec<Site>>,
) {
    let function = &module.functions[caller];
    let mut candidates = Vec::new();
    let mut uses = HashMap::<mir::LocalId, Uses>::new();
    let mut writes = vec![0_usize; function.body.locals.len()];
    for p in &function.params {
        writes[super::graph::index(p.local)] += 1;
    }
    for (block, body) in function.body.blocks.iter() {
        for (statement, stmt) in body.statements.iter().enumerate() {
            let Some(local) = allocation::defined_local(stmt) else {
                continue;
            };
            writes[super::graph::index(local)] += 1;
            let mir::StatementKind::Call(mir::CallEffect::Value { call, .. }) = &stmt.kind else {
                continue;
            };
            let mir::CallTarget::Direct(callee) = call.target else {
                continue;
            };
            if !Projection::candidate(module, &function.body.locals[local].ty) {
                continue;
            }
            let source = field_readers::source_function(module, callee).or_else(|| match callee {
                mir::Callee::User(id)
                    if matches!(
                        module.meta.callable_signature_subject(id),
                        Some(mir::CallableSignatureSubject::Odr(_))
                    ) =>
                {
                    inline::owner(module, id)
                }
                _ => None,
            });
            if let Some(source) = source {
                uses.entry(local).or_default();
                candidates.push((block, statement, local, callee, source));
            }
        }
    }
    if uses.is_empty() {
        return;
    }
    for (_, body) in function.body.blocks.iter() {
        mir::visit_block_exprs(body, &mut |expr| {
            match expr.kind {
                mir::ExprKind::Local(id) => {
                    if let Some(u) = uses.get_mut(&id) {
                        u.reads += 1;
                    }
                }
                mir::ExprKind::AddressOf { local, .. } => {
                    if let Some(u) = uses.get_mut(&local) {
                        u.excluded = true;
                    }
                }
                _ => {}
            }
            if let Some((id, part)) = Part::read(expr)
                && let Some(u) = uses.get_mut(&id)
            {
                u.projections += 1;
                match part {
                    Part::Tag(_) => u.tag = true,
                    Part::Field(i) => {
                        if u.field.replace(i).is_some_and(|prev| prev != i) {
                            u.excluded = true;
                        }
                    }
                }
            }
        });
    }
    for (block, statement, result, callee, source) in candidates {
        let u = &uses[&result];
        if writes[super::graph::index(result)] != 1
            || u.excluded
            || u.reads == 0
            || u.reads != u.projections
        {
            continue;
        }
        if let Some(projection) =
            Projection::new(module, &function.body.locals[result].ty, u.field, u.tag)
        {
            out.entry(source).or_default().push(Site {
                caller,
                block,
                statement,
                result,
                callee,
                projection,
            });
        }
    }
}

pub(super) fn run(
    module: &mut mir::Module,
    inliner: &mut inline::Session,
    registry: &mut LocalValueRegistry,
) {
    let mut groups = BTreeMap::new();
    for (id, _) in module.functions.iter() {
        if matches!(
            module.meta.callable_signature_subject(id),
            Some(mir::CallableSignatureSubject::Strong(_))
        ) {
            sites(module, id, &mut groups);
        }
    }
    let mut replacements: BTreeMap<_, HashMap<_, _>> = BTreeMap::new();
    for (source, sites) in groups {
        // One body per original in this Cone. A tag-only use can share the
        // projected pair used at other sites, without another function clone.
        let projection = sites
            .iter()
            .max_by_key(|s| s.projection.has_member())
            .unwrap()
            .projection
            .clone();
        let Some(original) = inliner.reader_template(module, sites[0].callee) else {
            continue;
        };
        let mut body = original.clone();
        if !projection.rewrite_returns(&mut body) {
            continue;
        }
        let exact = &mut module.meta.source_exact_types;
        let Some(result) = projection.exact_result(exact) else {
            continue;
        };
        let Some(params) = body
            .params
            .iter()
            .map(|p| exact.get(&p.ty).map(|e| e.identity_record().id()))
            .collect::<Option<Vec<_>>>()
        else {
            continue;
        };
        let signature = ExactCallableSignature::new(Effect::Ordinary, None, params, result);
        let key = GeneratedCallableKey::ValueSpecialization {
            cone: module.cone,
            function: source,
            signature: signature.clone(),
        };
        body.name = format!("{}.$result", body.name);
        let worker = module.functions.alloc(body);
        private_calls::register(module, worker, key, signature, registry);
        inliner.register_reader(module, worker);
        for site in sites
            .into_iter()
            .filter(|s| projection.covers(&s.projection))
        {
            let owner = inline::owner(module, site.caller)
                .expect("a value specialization has a Strong caller");
            let body = &mut module.functions[site.caller].body;
            let local = body.locals.alloc(mir::Local {
                name: "$projected.result".into(),
                ty: projection.result_type(),
                mutable: false,
                debug_variable: Default::default(),
            });
            registry.record_generated_local(
                site.caller,
                local,
                owner,
                StructuralDefinitionSiteRole::SyntheticValue,
                SyntheticLocalRole::Temporary,
            );
            let mir::StatementKind::Call(mir::CallEffect::Value { destination, call }) =
                &mut body.blocks[site.block].statements[site.statement].kind
            else {
                unreachable!()
            };
            *destination = local;
            call.target = mir::CallTarget::Direct(mir::Callee::User(worker));
            replacements
                .entry(site.caller)
                .or_default()
                .insert(site.result, (local, projection.clone()));
        }
    }
    for (id, mapping) in replacements {
        for (_, block) in module.functions[id].body.blocks.iter_mut() {
            mir::visit_block_exprs_mut(block, &mut |expr| {
                if let Some((old, part)) = Part::read(expr)
                    && let Some((local, projection)) = mapping.get(&old)
                {
                    expr.kind = projection.read(*local, part).kind;
                }
            });
        }
    }
}
