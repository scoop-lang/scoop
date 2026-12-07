//! Match ordinary conditional edges after the last MIR control-flow rewrite.
use std::collections::HashSet;

use super::{mir, observation::Observer};
use scoop_profile::{Count, FeedbackConsumer, PositionKind};

pub(super) fn apply(module: &mut mir::Module, observer: Option<&Observer<'_>>) {
    let profiling = &module.meta.profiling;
    let Some(feedback) = &profiling.feedback else {
        return;
    };
    let mut candidates = Vec::new();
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
            let mir::Terminator::Branch {
                profile: Some(origins),
                weights,
                then_block,
                else_block,
                ..
            } = &mut block.terminator
            else {
                continue;
            };
            if weights.is_some() || then_block == else_block {
                continue;
            }
            let edges = origins.each_ref().map(|origin| origin.resolve(profiling));
            let logical_true = usize::from(origins[0].kind != PositionKind::ThenEdge);
            if !seen.insert(edges[logical_true].clone()) {
                repeated.insert(edges[logical_true].clone());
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
        let ambiguous = repeated.contains(&edges[logical_true]);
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

pub(super) fn scaled(counts: [u128; 2]) -> Option<[u32; 2]> {
    let scale = counts[0].max(counts[1]).div_ceil(u128::from(u32::MAX));
    (scale != 0).then(|| counts.map(|count| count.div_ceil(scale).max(1) as u32))
}

#[cfg(test)]
mod tests {
    use super::scaled;
    #[test]
    fn weights_preserve_order_zero_edges_and_large_counts() {
        assert_eq!(scaled([0, 0]), None);
        assert_eq!(scaled([99, 1]), Some([99, 1]));
        assert_eq!(scaled([0, 99]), Some([1, 99]));
        assert_eq!(scaled([u128::from(u64::MAX), 0]), Some([u32::MAX, 1]));
        assert_eq!(scaled([2, u128::from(u32::MAX) + 1]), Some([1, 1 << 31]));
    }
}
