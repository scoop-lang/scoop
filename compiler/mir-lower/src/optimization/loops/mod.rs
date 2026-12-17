//! Shared induction analysis, array fusion and check elimination. Only native
//! cooperative polling needs a bounded clone or an explicit preheader.

use std::collections::BTreeSet;

use scoop_identity::{StructuralDefinitionSiteRole, SyntheticLocalRole};

use super::{inline, mir};
use crate::local_values::LocalValueRegistry;

mod checks;
mod copy;
mod feedback;
mod fusion;
mod header;
mod inlining;
mod linear;
mod native;
mod operations;
mod profile;
mod recognize;
mod region;
mod trip_count;
mod values;

pub(super) use inlining::CallRanges;

struct Loop {
    header: mir::BlockId,
    body: region::Region,
    index: mir::LocalId,
    bound: mir::Expr,
    kind: mir::IntegerKind,
    step: i128,
    nonnegative: bool,
    header_chain: Vec<mir::BlockId>,
    temporaries: BTreeSet<mir::LocalId>,
    index_snapshots: BTreeSet<mir::LocalId>,
}

pub(super) fn run(
    module: &mut mir::Module,
    registry: &mut LocalValueRegistry,
    poll_chunk: Option<u32>,
    options: scoop_profile::ProfileOptimizations,
    observer: Option<&super::observation::Observer<'_>>,
) {
    let train_counters = module.meta.profiling.instrumentation
        == scoop_profile::Instrumentation::Generate
        && options.counter_layout == scoop_profile::CounterLayout::Tree;
    let functions = module
        .functions
        .iter()
        .map(|(id, _)| id)
        .collect::<Vec<_>>();
    for id in functions {
        let Some(owner) = inline::owner(module, id) else {
            continue;
        };
        let function = &module.functions[id];
        if function.gc_effect != mir::GcEffect::Managed {
            continue;
        }
        fusion::run(module, id, owner, registry);
        let function = &module.functions[id];
        let headers = function.body.loop_headers.clone();
        let trips = (options.loop_unroll
            && !headers.is_empty()
            && module.meta.profiling.feedback.is_some())
        .then(|| feedback::Sources::new(&function.body, &module.meta.profiling));
        for target in headers {
            let function = &module.functions[id];
            let incoming = linear::predecessors(&function.body);
            let Some(head) =
                header::analyze(module, function, target.header(), &incoming, train_counters)
            else {
                continue;
            };
            let Some(original) = recognize::shape(function, target.header(), &head, &incoming)
            else {
                continue;
            };
            // A projected loop requiring a dynamic guard is only valid on
            // its guarded path. Keep the original checks in the general loop.
            let Some(chunk) = poll_chunk else {
                if let Some(projection) =
                    checks::project(module, function, target.header(), &head, &original)
                    && projection.guards.is_empty()
                {
                    module.functions[id].body = projection.body;
                }
                continue;
            };
            // A checked failure is now an ordinary side exit. Fold proven
            // checks before accepting that region, so it can still vectorize.
            let batch = train_counters
                && original
                    .header_chain
                    .iter()
                    .chain(&original.body.blocks)
                    .any(|id| profile::has_marker(&function.body.blocks[*id]));
            if recognize::short(&head, &original, chunk)
                && (recognize::supported(module, function, &original, operations::Scope::Bounded)
                    || (batch && profile::eligible(function, &original)))
            {
                native::move_short_poll(&mut module.functions[id].body, target, head.preheader);
                continue;
            }
            let trip = trips.as_ref().and_then(|sources| {
                sources.trip(function, &module.meta.profiling, &head, &original)
            });
            let (mut counted, mut projected, guards) = if batch {
                if !profile::eligible(function, &original)
                    || recognize::short(&head, &original, chunk)
                {
                    continue;
                }
                (original, None, Vec::new())
            } else if let Some(projection) =
                checks::project(module, function, target.header(), &head, &original)
            {
                (projection.counted, Some(projection.body), projection.guards)
            } else if recognize::eligible(
                module,
                function,
                &head,
                &original,
                chunk,
                operations::Scope::Bounded,
            ) {
                (original, None, Vec::new())
            } else {
                continue;
            };
            let function = &mut module.functions[id];
            if guards.is_empty()
                && let Some(body) = projected.take()
            {
                function.body = body;
            }
            linear::merge(&mut function.body, &counted.header_chain);
            let source = if let Some(mut body) = projected {
                counted.body.merge(&mut body);
                counted
                    .body
                    .blocks
                    .iter()
                    .map(|&id| (id, body.blocks[id].clone()))
                    .collect()
            } else {
                counted.body.merge(&mut function.body);
                counted
                    .body
                    .blocks
                    .iter()
                    .map(|&id| (id, function.body.blocks[id].clone()))
                    .collect()
            };
            let counter = function.body.locals.alloc(mir::Local {
                debug_variable: Default::default(),
                name: format!("$poll.remaining.{}", function.body.locals.len()),
                ty: mir::Type::Integer(counted.counter_kind()),
                mutable: true,
            });
            registry.record_generated_local(
                id,
                counter,
                owner,
                StructuralDefinitionSiteRole::SyntheticValue,
                SyntheticLocalRole::Temporary,
            );
            let full = copy::body(
                function,
                &counted.body,
                source,
                &counted.temporaries,
                registry,
                owner,
                id,
            );
            if let Some(trip) = trip {
                if let Some(preference) = trip.preference {
                    module
                        .meta
                        .profiling
                        .loop_latches
                        .entry(id)
                        .or_default()
                        .insert(full.latch, preference);
                }
                if let Some(observer) = observer {
                    observer.loop_trip(trip);
                }
            }
            native::expand(
                &mut function.body,
                counted,
                counter,
                full,
                &guards,
                batch,
                chunk,
            );
        }
    }
}
