//! Place hot direct callers and callees next to each other in the final image.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HotCall {
    pub caller: String,
    pub callee: String,
    pub count: u64,
}

/// Each Cone has already summed distinct sites for the same two functions.
/// Identical ODR bodies can supply a copy of the same edge in several Cones.
pub fn function_order<'a>(calls: impl IntoIterator<Item = &'a HotCall>) -> Vec<String> {
    let mut pairs = BTreeMap::new();
    for call in calls {
        if call.caller != call.callee && call.count != 0 {
            let weight = pairs
                .entry((call.caller.as_str(), call.callee.as_str()))
                .or_insert(0);
            *weight = (*weight).max(call.count);
        }
    }
    let mut pairs: Vec<_> = pairs.into_iter().collect();
    pairs.sort_by_key(|&(names, count)| (std::cmp::Reverse(count), names));
    let mut next = BTreeMap::new();
    let mut previous = BTreeMap::new();
    let mut accepted = Vec::new();
    for ((caller, callee), _) in pairs {
        if !next.contains_key(caller) && !previous.contains_key(callee) {
            next.insert(caller, callee);
            previous.insert(callee, caller);
            accepted.push(caller);
        }
    }
    // Follow chains from their heads first. A cycle starts at the caller of
    // its strongest edge, retaining all other adjacencies in that component.
    let mut seen = BTreeSet::new();
    let mut order = Vec::new();
    for mut symbol in accepted
        .iter()
        .copied()
        .filter(|s| !previous.contains_key(s))
        .chain(accepted.iter().copied())
    {
        while seen.insert(symbol) {
            order.push(symbol.to_owned());
            let Some(&successor) = next.get(symbol) else {
                break;
            };
            symbol = successor;
        }
    }
    order
}
