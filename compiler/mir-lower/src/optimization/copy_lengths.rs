//! Select a short length only at a uniquely matched original copy.

use super::{branch_weights, mir};
use std::collections::BTreeMap;

pub(super) fn apply(module: &mut mir::Module) {
    let profiling = &module.meta.profiling;
    let Some(feedback) = &profiling.feedback else {
        return;
    };
    let mut sites = BTreeMap::new();
    for function in module
        .functions
        .values()
        .chain(module.release_hooks.values().map(|hook| &hook.code))
    {
        let mut pending = vec![function.body.entry];
        let mut seen = vec![false; function.body.blocks.len()];
        while let Some(id) = pending.pop() {
            if std::mem::replace(&mut seen[super::graph::index(id)], true) {
                continue;
            }
            let block = &function.body.blocks[id];
            pending.extend(block.terminator.successors().chain(block.unwind));
            mir::visit_block_exprs(block, &mut |expression| {
                if let mir::ExprKind::StringCopy(operation, Some(marker)) = &expression.kind
                    && operation.dynamic_write()
                {
                    let site = marker.resolve(profiling);
                    if site
                        .inlined_at
                        .iter()
                        .all(|frame| matches!(frame, scoop_profile::InlineOrigin::Call(_)))
                    {
                        sites
                            .entry(site)
                            .and_modify(|unique| *unique = false)
                            .or_insert(true);
                    }
                }
            });
        }
    }
    module.meta.profiling.copy_length_hints = sites
        .into_iter()
        .filter(|(_, unique)| *unique)
        .filter_map(|(site, _)| {
            let (size, hits, rest) = feedback.copy_lengths.get(&site)?.preferred()?;
            Some((site, (size, branch_weights::scaled([hits, rest])?)))
        })
        .collect();
}
