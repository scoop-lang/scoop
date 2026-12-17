//! Fold chains of effect-free tests of the same local after copy propagation.

use std::collections::HashSet;

use la_arena::Arena;
use scoop_mir as mir;

use super::graph::{self, index};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Subject {
    Integer(mir::LocalId),
    Tag(mir::LocalId),
}

impl Subject {
    fn local(self) -> mir::LocalId {
        match self {
            Self::Integer(local) | Self::Tag(local) => local,
        }
    }
}

#[derive(Clone, Copy)]
struct Test {
    subject: Subject,
    bits: u64,
    matched: mir::BlockId,
    next: mir::BlockId,
}

fn decision(terminator: &mir::Terminator, enums: &Arena<mir::EnumDef>) -> Option<Test> {
    let mir::Terminator::Branch {
        cond,
        then_block,
        else_block,
        ..
    } = terminator
    else {
        return None;
    };
    let (subject, bits) = match &cond.kind {
        mir::ExprKind::IntegerCompare {
            operation,
            lhs,
            rhs,
        } if operation.operator() == mir::IntegerComparisonOperator::Equal => {
            let (mir::ExprKind::Local(local), mir::ExprKind::IntegerLiteral(literal)) =
                (&lhs.kind, &rhs.kind)
            else {
                return None;
            };
            (Subject::Integer(*local), literal.raw_bits())
        }
        mir::ExprKind::VariantTest { operand, variant }
            if enums[variant.enum_id()].representation == mir::EnumRepresentation::Algebraic =>
        {
            let mir::ExprKind::Local(local) = operand.kind else {
                return None;
            };
            (Subject::Tag(local), u64::from(variant.variant_index()))
        }
        _ => return None,
    };
    Some(Test {
        subject,
        bits,
        matched: *then_block,
        next: *else_block,
    })
}

pub(super) fn run(module: &mut mir::Module) {
    for (_, function) in module.functions.iter_mut() {
        let body = &mut function.body;
        if body.blocks.len() < 3 {
            continue;
        }
        let tests: Vec<_> = body
            .blocks
            .iter()
            .map(|(id, block)| (id, decision(&block.terminator, &module.enums)))
            .collect();
        if tests
            .iter()
            .filter(|(_, test)| test.is_some())
            .take(3)
            .count()
            < 3
        {
            continue;
        }
        let mut incoming = vec![0usize; body.blocks.len()];
        let mut addressed = HashSet::new();
        for (_, block) in body.blocks.iter() {
            for target in block.terminator.successors().chain(block.unwind) {
                incoming[index(target)] += 1;
            }
            mir::visit_block_exprs(block, &mut |expr| {
                if let mir::ExprKind::AddressOf { local, .. } = expr.kind {
                    addressed.insert(local);
                }
            });
        }
        // A dispatch cannot bypass a second entry or a required loop poll.
        incoming[index(body.entry)] += 1;
        for header in &body.loop_headers {
            incoming[index(header.header())] += 1;
            if header.native_poll() != header.header() {
                incoming[index(header.native_poll())] += 1;
            }
        }
        let mut cyclic = None;
        let mut consumed = vec![false; tests.len()];
        for &(head, first) in &tests {
            let Some(first) = first else { continue };
            if consumed[index(head)]
                || addressed.contains(&first.subject.local())
                || tests[index(first.next)]
                    .1
                    .is_none_or(|test| test.subject != first.subject)
            {
                continue;
            }
            let mut cases = vec![(first.bits, first.matched)];
            let mut seen = HashSet::from([first.bits]);
            let mut rest = Vec::new();
            let mut next = first.next;
            while incoming[index(next)] == 1
                && !consumed[index(next)]
                && body.blocks[next].statements.is_empty()
                && body.blocks[next].unwind == body.blocks[head].unwind
                && let Some(test) = tests[index(next)].1
                && first.subject == test.subject
                && seen.insert(test.bits)
            {
                rest.push(next);
                cases.push((test.bits, test.matched));
                next = test.next;
            }
            if cases.len() < 3 {
                continue;
            }
            // LLVM recognizes these chains inside loops. Rewriting them here
            // also changes the layout of neighboring hot paths in the caller.
            if cyclic.get_or_insert_with(|| graph::cyclic_nodes(&graph::block_edges(body)))
                [index(head)]
            {
                continue;
            }
            let local = first.subject.local();
            let operand = mir::Expr::local(local, body.locals[local].ty.clone());
            let value = match first.subject {
                Subject::Integer(_) => operand,
                Subject::Tag(_) => mir::Expr::enum_tag(operand),
            };
            let edges = |id: mir::BlockId| match &body.blocks[id].terminator {
                mir::Terminator::Branch { profile, .. } => profile.as_deref(),
                _ => None,
            };
            let origins = (|| {
                let last = rest.last().copied().unwrap_or(head);
                let otherwise = edges(last)?[1].clone();
                let cases = std::iter::once(head)
                    .chain(rest.iter().copied())
                    .zip(&cases)
                    .map(|(id, (bits, _))| Some((*bits, edges(id)?[0].clone())))
                    .collect::<Option<_>>()?;
                Some(Box::new(scoop_profile::SwitchEdges { otherwise, cases }))
            })();
            body.blocks[head].terminator = mir::Terminator::Switch {
                value,
                profile: origins,
                weights: None,
                cases,
                otherwise: next,
            };
            consumed[index(head)] = true;
            for id in rest {
                consumed[index(id)] = true;
                body.blocks[id].terminator = mir::Terminator::Unreachable;
            }
        }
    }
}
