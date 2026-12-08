//! Match ordinary conditional edges after the last MIR control-flow rewrite.
use std::collections::HashSet;

use super::{mir, observation::Observer};
use scoop_profile::{Count, FeedbackConsumer, PositionKind};

pub(super) fn apply(
    module: &mut mir::Module,
    observer: Option<&Observer<'_>>,
    options: scoop_profile::ProfileOptimizations,
) {
    let profiling = &module.meta.profiling;
    let Some(feedback) = &profiling.feedback else {
        return;
    };
    let mut candidates = Vec::new();
    let mut switches = Vec::new();
    let mut seen = HashSet::new();
    let mut repeated = HashSet::new();
    for function in module.functions.iter_mut().map(|(_, f)| f).chain(
        module
            .release_hooks
            .iter_mut()
            .map(|(_, hook)| &mut hook.code),
    ) {
        let body = &mut function.body;
        let mut reachable = vec![false; body.blocks.len()];
        let mut pending = vec![body.entry];
        while let Some(id) = pending.pop() {
            if std::mem::replace(&mut reachable[mir::cfg::index(id)], true) {
                continue;
            }
            let block = &body.blocks[id];
            pending.extend(block.terminator.successors().chain(block.unwind));
        }
        for ((block_id, block), live) in body.blocks.iter_mut().zip(reachable) {
            if !live {
                continue;
            }
            let (origins, weights, then_block, else_block) = match &mut block.terminator {
                mir::Terminator::Switch {
                    profile: Some(origins),
                    weights,
                    cases,
                    ..
                } => {
                    if options.switch_weights
                        && let Some(markers) = origins.ordered(cases.iter().map(|(bits, _)| *bits))
                    {
                        let keys =
                            std::iter::once(None).chain(cases.iter().map(|(bits, _)| Some(*bits)));
                        let edges: Vec<_> = keys
                            .zip(markers)
                            .map(|(bits, marker)| (bits, marker.resolve(profiling)))
                            .collect();
                        for (_, counter) in &edges {
                            if !seen.insert(counter.clone()) {
                                repeated.insert(counter.clone());
                            }
                        }
                        switches.push((function.name.as_str(), block_id, weights, edges));
                    }
                    continue;
                }
                mir::Terminator::Branch {
                    profile: Some(origins),
                    weights,
                    then_block,
                    else_block,
                    ..
                } => (origins, weights, then_block, else_block),
                _ => continue,
            };
            if weights.is_some() || then_block == else_block {
                continue;
            }
            let edges = origins.each_ref().map(|origin| origin.resolve(profiling));
            let logical_true = usize::from(origins[0].kind != PositionKind::ThenEdge);
            for edge in &edges {
                if !seen.insert(edge.clone()) {
                    repeated.insert(edge.clone());
                }
            }
            candidates.push((
                function.name.as_str(),
                block_id,
                weights,
                edges,
                logical_true,
            ));
        }
    }
    let mut used = Vec::new();
    for (function, block, weights, edges, logical_true) in candidates {
        let counts = edges.each_ref().map(|edge| feedback.scoped_count(edge));
        let ambiguous = edges.iter().any(|edge| repeated.contains(edge));
        if !ambiguous
            && let [
                Count::Observed {
                    value: t,
                    partial: false,
                },
                Count::Observed {
                    value: f,
                    partial: false,
                },
            ] = counts
        {
            *weights = scaled([t.into(), f.into()]);
            if weights.is_some() {
                used.push(edges[logical_true].location);
            }
        }
        if let Some(observer) = observer {
            observer.branch(mir::optimization_report::BranchFeedback {
                function: function.into(),
                block,
                edges,
                counts,
                weights: *weights,
                ambiguous,
            });
        }
    }
    let mut used_switches = Vec::new();
    for (function, block, weights, edges) in switches {
        let ambiguous = edges.iter().any(|(_, edge)| repeated.contains(edge));
        let rows: Vec<_> = edges
            .into_iter()
            .map(|(bits, edge)| {
                let count = feedback.scoped_count(&edge);
                (bits, edge, count)
            })
            .collect();
        if !ambiguous
            && let Some(scaled) =
                switch_weights(rows.iter().map(|(case, _, count)| (*case, *count)))
        {
            *weights = Some(Box::new(scaled));
            used_switches.push(rows[0].1.location);
        }
        if let Some(observer) = observer {
            let ordered = weights
                .as_ref()
                .and_then(|w| w.ordered(rows[1..].iter().map(|r| r.0.expect("case after default"))))
                .map(|values| values.into_iter().copied().collect());
            observer.switch(mir::optimization_report::SwitchFeedback {
                function: function.into(),
                block,
                edges: rows,
                weights: ordered,
                ambiguous,
            });
        }
    }
    if !used_switches.is_empty() {
        module
            .meta
            .profiling
            .used
            .entry(FeedbackConsumer::SwitchWeights)
            .or_default()
            .extend(used_switches);
    }
    if !used.is_empty() {
        module
            .meta
            .profiling
            .used
            .entry(FeedbackConsumer::BranchWeights)
            .or_default()
            .extend(used);
    }
}

fn switch_weights(
    rows: impl IntoIterator<Item = (Option<u64>, Count)>,
) -> Option<scoop_profile::SwitchEdges<u32>> {
    let exact = |count: Count| match count {
        Count::Observed {
            value,
            partial: false,
        } => Some(value),
        _ => None,
    };
    let mut rows = rows.into_iter();
    let (None, default) = rows.next()? else {
        return None;
    };
    scoop_profile::SwitchEdges {
        otherwise: exact(default)?,
        cases: rows
            .map(|(bits, count)| Some((bits?, exact(count)?)))
            .collect::<Option<_>>()?,
    }
    .weights()
}

pub(super) fn scaled(counts: [u128; 2]) -> Option<[u32; 2]> {
    let scale = counts[0].max(counts[1]).div_ceil(u128::from(u32::MAX));
    (scale != 0).then(|| counts.map(|count| count.div_ceil(scale).max(1) as u32))
}

#[cfg(test)]
mod tests {
    use super::scaled;
    #[test]
    fn multiway_requires_every_case_and_preserves_measured_zeros() {
        use scoop_profile::{Count, MissingCount};
        let observed = |value| Count::Observed {
            value,
            partial: false,
        };
        let mut rows = [
            (None, observed(0)),
            (Some(8), observed(7)),
            (Some(3), observed(90)),
        ];
        let weights = super::switch_weights(rows).unwrap();
        assert_eq!(weights.otherwise, 1);
        assert_eq!(weights.cases[&3], 90);
        rows[1].1 = Count::Observed {
            value: 7,
            partial: true,
        };
        assert!(super::switch_weights(rows).is_none());
        rows[1].1 = Count::Missing(MissingCount::MissingRecord);
        assert!(super::switch_weights(rows).is_none());
        for row in &mut rows {
            row.1 = observed(0);
        }
        assert!(super::switch_weights(rows).is_none());
    }
    #[test]
    fn weights_preserve_order_zero_edges_and_large_counts() {
        assert_eq!(scaled([0, 0]), None);
        assert_eq!(scaled([99, 1]), Some([99, 1]));
        assert_eq!(scaled([0, 99]), Some([1, 99]));
        assert_eq!(scaled([u128::from(u64::MAX), 0]), Some([u32::MAX, 1]));
        assert_eq!(scaled([2, u128::from(u32::MAX) + 1]), Some([1, 1 << 31]));
    }
}
