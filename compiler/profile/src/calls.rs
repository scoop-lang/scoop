//! Measured direct call edges and residual machine entry counts.

use std::collections::{BTreeMap, BTreeSet};

use crate::{BodyId, BodyKey, Count, Counter, Feedback, MissingCount};

#[derive(Debug)]
pub struct InlinedCall {
    pub target: BodyId,
    /// Absent for a compiler-generated caller or call site.
    pub origin: Option<(BodyKey, Counter)>,
}

#[derive(Debug, Default)]
pub(crate) struct DirectCalls(BTreeMap<BodyKey, BTreeMap<Counter, (BodyId, Count)>>);

impl DirectCalls {
    pub(crate) fn record(&mut self, caller: BodyKey, site: &Counter, target: BodyId, count: Count) {
        self.0
            .entry(caller)
            .or_default()
            .entry(site.clone())
            .and_modify(|(previous, total)| {
                *total = if *previous == target
                    && !matches!(*total, Count::Missing(MissingCount::UnmatchedContext))
                {
                    crate::feedback::add_count(*total, count)
                } else {
                    Count::Missing(MissingCount::UnmatchedContext)
                };
            })
            .or_insert((target, count));
    }

    fn exact(&self, caller: BodyKey, site: &Counter, target: BodyId) -> Option<u64> {
        let &(
            trained_target,
            Count::Observed {
                value,
                partial: false,
            },
        ) = self.0.get(&caller)?.get(site)?
        else {
            return None;
        };
        (trained_target == target).then_some(value)
    }
}

impl Feedback {
    pub fn direct_call_count(
        &self,
        caller: BodyKey,
        site: &Counter,
        target: BodyId,
    ) -> Option<u64> {
        self.direct_calls.exact(caller, site, target)
    }

    /// Match current body fingerprints before subtracting calls removed after
    /// the baseline inliner. A cloned or ambiguous site cannot be apportioned.
    pub fn entry_counts(
        &self,
        bodies: impl IntoIterator<Item = BodyKey>,
        inlined: &[InlinedCall],
    ) -> BTreeMap<BodyId, u64> {
        let bodies: BTreeSet<_> = bodies.into_iter().collect();
        let mut entries = BTreeMap::new();
        let mut unknown = BTreeSet::new();
        for (_, body, count) in self.physical_functions() {
            let (Some(body), Count::Observed { value, partial }) = (body, count) else {
                continue;
            };
            if bodies.contains(&body) && (partial || entries.insert(body.body, value).is_some()) {
                unknown.insert(body.body);
            }
        }
        let mut seen = BTreeSet::new();
        for removed in inlined {
            let Some(entry) = entries.get_mut(&removed.target) else {
                continue;
            };
            let remaining = removed.origin.as_ref().and_then(|(caller, site)| {
                if !seen.insert((removed.target, caller, site)) {
                    return None;
                }
                let calls = self.direct_calls.exact(*caller, site, removed.target)?;
                entry.checked_sub(calls)
            });
            match remaining {
                Some(n) => *entry = n,
                None => {
                    unknown.insert(removed.target);
                }
            }
        }
        entries.retain(|body, _| !unknown.contains(body));
        entries
    }
}
