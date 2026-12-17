//! Deterministic selection over typed link members. Each target supplies its
//! atomic retention units and the edges carried by those units.
use scoop_identity::ConeIdentity;
use std::collections::{BTreeMap, btree_map::Entry};

/// An ODR definition belongs to the first provider of its complete member.
/// This order is separate from dependency-first startup order.
pub fn provider_order<P>(
    providers: impl IntoIterator<Item = P>,
    cone: impl Fn(&P) -> ConeIdentity,
) -> Vec<P> {
    let mut ordered: Vec<_> = providers.into_iter().collect();
    ordered.sort_unstable_by_key(cone);
    ordered
}

/// Return the reached members and their selected values. A dispatch edge can
/// become known only after both its call site and receiver have been visited.
pub fn reachable<K: Ord + Copy, V, E>(
    mut pending: Vec<K>,
    mut expand: impl FnMut(K, &mut Vec<K>) -> Result<V, E>,
) -> Result<BTreeMap<K, V>, E> {
    let mut selected = BTreeMap::new();
    while let Some(id) = pending.pop() {
        if let Entry::Vacant(slot) = selected.entry(id) {
            slot.insert(expand(id, &mut pending)?);
        }
    }
    Ok(selected)
}
