//! Strip mine bounded scalar kernels before safepoints and roots acquire identity.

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
    chunk: u32,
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
        fusion::run(module, id, owner, registry, chunk);
        let function = &module.functions[id];
        let headers = function.body.loop_header_polls.clone();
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
                move_short_poll(&mut module.functions[id].body, target, head.preheader);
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
                checks::project(module, function, target.header(), &head, &original, chunk)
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
            expand(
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

/// Keep the first handshake after the initializer and before the first test.
/// Back edges target the original test without passing through this entry edge.
fn move_short_poll(
    body: &mut mir::Body,
    target: mir::LoopHeaderPollTarget,
    preheader: mir::BlockId,
) {
    let entry = body.blocks.alloc(mir::BasicBlock {
        profile: None,
        name: format!("poll.entry.{}", body.blocks.len()),
        statements: Vec::new(),
        terminator_origin: Default::default(),
        terminator: mir::Terminator::Goto(target.header()),
        unwind: None,
    });
    body.blocks[preheader].terminator = mir::Terminator::Goto(entry);
    let site = body
        .loop_header_polls
        .iter_mut()
        .find(|poll| **poll == target)
        .expect("recognized loop has a poll");
    *site = mir::LoopHeaderPollTarget::new(entry);
}

fn expand(
    body: &mut mir::Body,
    counted: Loop,
    counter: mir::LocalId,
    full: region::Region,
    guards: &[checks::facts::Guard],
    batch: bool,
    chunk: u32,
) {
    let counter_kind = counted.counter_kind();
    let iterations = counted.trip_count();
    let Loop {
        header,
        body: inner,
        index,
        bound,
        kind,
        step,
        index_snapshots,
        ..
    } = counted;
    let span = full
        .blocks
        .iter()
        .flat_map(|&block| &body.blocks[block].statements)
        .last()
        .expect("counted loop updates its index")
        .span;
    let constant = |value| trip_count::literal(counter_kind, u64::from(value));
    let read = || mir::Expr::local(counter, mir::Type::Integer(counter_kind));
    let compare = |operator, rhs| {
        mir::Expr::integer_compare(
            mir::IntegerComparisonOperation::new(counter_kind, operator),
            read(),
            rhs,
        )
    };
    let clamp = body.blocks.alloc(mir::BasicBlock {
        profile: None,
        terminator_origin: Default::default(),
        name: format!("poll.clamp.{}", body.blocks.len()),
        statements: vec![mir::Statement {
            debug_origin: Default::default(),
            kind: mir::StatementKind::Assign {
                local: counter,
                value: constant(chunk),
            },
            span,
        }],
        terminator: mir::Terminator::Goto(full.entry),
        unwind: None,
    });
    let mut full_entry = clamp;
    for guard in guards.iter().rev() {
        use checks::facts::Guard;
        use mir::IntegerComparisonOperator as Cmp;
        let index = || mir::Expr::local(index, mir::Type::Integer(kind));
        let (lhs, operator, rhs) = match guard {
            Guard::Length(length) if step > 0 => {
                (bound.clone(), Cmp::LessThanOrEqual, length.expression())
            }
            Guard::Length(length) => (index(), Cmp::LessThan, length.expression()),
            Guard::Nonnegative if step > 0 => (
                index(),
                Cmp::GreaterThanOrEqual,
                trip_count::literal(kind, 0),
            ),
            Guard::Nonnegative => {
                // For integer i > bound, bound >= -1 suffices for the whole chunk.
                let minus_one = if kind == mir::IntegerKind::SIGNED_32 {
                    u64::from(u32::MAX)
                } else {
                    u64::MAX
                };
                (
                    bound.clone(),
                    Cmp::GreaterThanOrEqual,
                    trip_count::literal(kind, minus_one),
                )
            }
        };
        full_entry = body.blocks.alloc(mir::BasicBlock {
            profile: None,
            terminator_origin: Default::default(),
            name: format!("poll.bounds.{}", body.blocks.len()),
            statements: Vec::new(),
            terminator: mir::Terminator::Branch {
                profile: None,
                weights: None,
                cond: mir::Expr::integer_compare(
                    mir::IntegerComparisonOperation::new(kind, operator),
                    lhs,
                    rhs,
                ),
                then_block: full_entry,
                else_block: inner.entry,
            },
            unwind: None,
        });
    }
    let chunk_entry = body.blocks.alloc(mir::BasicBlock {
        profile: None,
        terminator_origin: Default::default(),
        name: format!("poll.chunk.{}", body.blocks.len()),
        statements: vec![mir::Statement {
            debug_origin: Default::default(),
            kind: mir::StatementKind::ValDecl {
                local: counter,
                init: iterations,
            },
            span,
        }],
        terminator: mir::Terminator::Branch {
            profile: None,
            weights: None,
            cond: compare(
                mir::IntegerComparisonOperator::GreaterThanOrEqual,
                constant(chunk),
            ),
            then_block: full_entry,
            else_block: inner.entry,
        },
        unwind: None,
    });
    let mir::Terminator::Branch {
        then_block,
        profile,
        ..
    } = &mut body.blocks[header].terminator
    else {
        unreachable!("recognized conditional header")
    };
    *then_block = chunk_entry;
    // Back edges now skip this condition until a whole chunk has finished.
    *profile = None;
    let full_exit = if batch {
        profile::completion(body, header, &full, chunk)
    } else {
        header
    };
    // The profiled tail visits its original header (and its counters) each time.
    let tail = (guards.is_empty() && !batch).then_some((inner, header));
    for (inner, exit) in std::iter::once((full, full_exit)).chain(tail) {
        // The back edge skips the outer header. A saved pre-increment index
        // must name this iteration even after the induction variable changes.
        let snapshots = index_snapshots.iter().map(|&local| mir::Statement {
            debug_origin: Default::default(),
            kind: mir::StatementKind::Assign {
                local,
                value: mir::Expr::local(index, mir::Type::Integer(kind)),
            },
            span,
        });
        body.blocks[inner.entry].statements.splice(0..0, snapshots);
        body.blocks[inner.latch].statements.push(mir::Statement {
            debug_origin: Default::default(),
            kind: mir::StatementKind::Assign {
                local: counter,
                value: mir::Expr::integer_binary(
                    mir::IntegerBinaryOperation::new(
                        counter_kind,
                        mir::IntegerBinaryOperator::Subtract,
                    ),
                    read(),
                    constant(1),
                ),
            },
            span,
        });
        body.blocks[inner.latch].terminator = mir::Terminator::Branch {
            profile: None,
            weights: None,
            cond: compare(mir::IntegerComparisonOperator::NotEqual, constant(0)),
            then_block: inner.entry,
            else_block: exit,
        };
    }
    // Guarded kernels retain the original checked scalar path. Otherwise the
    // scalar tail is bounded too. Only the original header remains a poll target.
}
