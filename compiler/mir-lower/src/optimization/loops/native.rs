//! Transform the native polling schedule only after proving the loop shape.
use super::*;

/// Keep the first handshake after the initializer and before the first test.
/// Back edges target the original test without passing through this entry edge.
pub(super) fn move_short_poll(
    body: &mut mir::Body,
    target: mir::LoopHeader,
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
        .loop_headers
        .iter_mut()
        .find(|poll| **poll == target)
        .expect("recognized loop has a poll");
    site.set_entry_poll(entry);
}

pub(super) fn expand(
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
