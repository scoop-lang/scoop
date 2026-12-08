//! Choose physical updates after all MIR cloning and control-flow transforms.
use std::collections::{BTreeMap, BTreeSet};

use scoop_profile::{BodyKey, Counter, CounterLayout, InlineOrigin, Instrumentation, Relation};

use super::{graph, mir, snapshots};

mod tree;

type Scope = (BodyKey, Vec<InlineOrigin>);

fn scope(counter: &Counter) -> Scope {
    (counter.location.body, counter.inlined_at.clone())
}

pub(super) fn apply(module: &mut mir::Module, mode: CounterLayout) {
    let profiling = &module.meta.profiling;
    if profiling.instrumentation != Instrumentation::Generate || mode == CounterLayout::Direct {
        return;
    }
    for function in module
        .functions
        .iter_mut()
        .map(|(_, f)| f)
        .chain(module.release_hooks.iter_mut().map(|(_, h)| &mut h.code))
    {
        let body = &mut function.body;
        let layout = Layout::new(body, profiling);
        let relations = if mode == CounterLayout::Tree {
            tree::relations(&layout, body)
        } else {
            layout.relations(body, profiling)
        };
        for (_, block) in body.blocks.iter_mut() {
            for statement in &mut block.statements {
                if let mir::StatementKind::ProfileCounter(marker) = &mut statement.kind {
                    marker.relation = relations
                        .get(&marker.resolve(profiling))
                        .cloned()
                        .map(Box::new);
                }
            }
        }
    }
}

// Divide linear execution into regions at joins and any expression that can
// escape, suspend or fail to return. Within a region every marker executes
// equally often, even when it is reached from more than one predecessor.
struct Layout {
    heads: Vec<usize>,
    tails: Vec<usize>,
    incoming: Vec<usize>,
    cyclic: Vec<bool>,
    groups: BTreeMap<(usize, Scope), Vec<Counter>>,
}

impl Layout {
    fn new(body: &mir::Body, profiling: &mir::MirProfiling) -> Self {
        let edges = graph::block_edges(body);
        let size = edges.len();
        let mut incoming = vec![0; size];
        incoming[graph::index(body.entry)] += 1;
        for &i in edges.iter().flatten() {
            incoming[i] += 1;
        }
        let mut next = vec![None; size];
        let mut continuation = vec![false; size];
        for (id, block) in body.blocks.iter() {
            if let mir::Terminator::Goto(target) = block.terminator
                && incoming[graph::index(target)] == 1
            {
                next[graph::index(id)] = Some(target);
                continuation[graph::index(target)] = true;
            }
        }
        let mut layout = Self {
            heads: vec![usize::MAX; size],
            tails: vec![0; size],
            incoming,
            cyclic: graph::cyclic_nodes(&edges),
            groups: BTreeMap::new(),
        };
        let mut occurrences = BTreeMap::<Counter, usize>::new();
        let mut region = 0;
        let order = body.blocks.iter().map(|(id, _)| id);
        for first in order
            .clone()
            .filter(|&id| !continuation[graph::index(id)])
            .chain(order)
        {
            let mut pending = Some(first);
            while let Some(id) = pending {
                let i = graph::index(id);
                if layout.heads[i] != usize::MAX {
                    break;
                }
                layout.heads[i] = region;
                for statement in &body.blocks[id].statements {
                    match &statement.kind {
                        mir::StatementKind::ProfileCounter(marker) => {
                            let counter = marker.resolve(profiling);
                            *occurrences.entry(counter.clone()).or_default() += 1;
                            if marker.step.get() != 1 {
                                continue;
                            }
                            layout
                                .groups
                                .entry((region, scope(&counter)))
                                .or_default()
                                .push(counter);
                        }
                        mir::StatementKind::Assign { value, .. }
                        | mir::StatementKind::ValDecl { init: value, .. }
                        | mir::StatementKind::Expr(value)
                            if completes(value) => {}
                        _ => region += 1,
                    }
                }
                layout.tails[i] = region;
                pending = next[i];
            }
            region += 1;
        }
        // The same observation can have multiple increments after cloning a
        // loop. Its combined slot is never a basis for one copy of the loop.
        layout.groups.retain(|_, counters| {
            counters.retain(|counter| occurrences[counter] == 1);
            counters.sort();
            !counters.is_empty()
        });
        layout
    }

    fn relations(
        &self,
        body: &mir::Body,
        profiling: &mir::MirProfiling,
    ) -> BTreeMap<Counter, Relation> {
        let mut differences = BTreeMap::new();
        let mut direct = BTreeSet::new();
        for (id, block) in body.blocks.iter() {
            let mir::Terminator::Branch {
                cond,
                profile: Some(origins),
                then_block,
                else_block,
                ..
            } = &block.terminator
            else {
                continue;
            };
            let i = graph::index(id);
            let dest = [graph::index(*then_block), graph::index(*else_block)];
            if dest[0] == dest[1] || dest.iter().any(|&i| self.incoming[i] != 1) || !completes(cond)
            {
                continue;
            }
            let edges = origins.each_ref().map(|marker| marker.resolve(profiling));
            let context = scope(&edges[0]);
            if scope(&edges[1]) != context {
                continue;
            }
            let Some(total) = self
                .groups
                .get(&(self.tails[i], context.clone()))
                .map(|v| &v[0])
            else {
                continue;
            };
            let edge_group = |index: usize| {
                let group = self
                    .groups
                    .get(&(self.heads[dest[index]], context.clone()))?;
                group.binary_search(&edges[index]).ok()?;
                Some(&group[0])
            };
            let (Some(a), Some(b)) = (edge_group(0), edge_group(1)) else {
                continue;
            };
            // In a loop retain the exit increment. Otherwise retain the false
            // edge. Both choices reconstruct the exact complementary count.
            let (derived, kept) = if !self.cyclic[dest[0]] && self.cyclic[dest[1]] {
                (b, a)
            } else {
                (a, b)
            };
            if total == kept
                || kept == derived
                || total == derived
                || direct.contains(derived)
                || [total, kept, derived]
                    .iter()
                    .any(|&c| differences.contains_key(c))
            {
                continue;
            }
            direct.insert(total.clone());
            direct.insert(kept.clone());
            differences.insert(
                derived.clone(),
                Relation::Difference {
                    total: total.clone(),
                    edge: kept.clone(),
                },
            );
        }
        let mut result = BTreeMap::new();
        for group in self.groups.values() {
            let anchor = &group[0];
            for counter in group {
                if let Some(difference) = differences.get(anchor) {
                    result.insert(counter.clone(), difference.clone());
                } else if counter != anchor {
                    result.insert(counter.clone(), Relation::Alias(anchor.clone()));
                }
            }
        }
        result
    }
}

pub(super) fn completes(expr: &mir::Expr) -> bool {
    use mir::ExprKind as E;
    match &expr.kind {
        E::Binary { lhs, rhs, .. }
        | E::IntegerBinary { lhs, rhs, .. }
        | E::IntegerCompare { lhs, rhs, .. }
        | E::IntegerCompareTo { lhs, rhs, .. }
        | E::IntegerShift {
            value: lhs,
            count: rhs,
            ..
        } => completes(lhs) && completes(rhs),
        E::Unary { operand, .. }
        | E::IntegerUnary { operand, .. }
        | E::IntegerConversion { operand, .. }
        | E::Retype { operand, .. } => completes(operand),
        _ => snapshots::total(expr),
    }
}
