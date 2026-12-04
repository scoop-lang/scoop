//! Locals holding the same current value. Only the destination changes version on a write.

use std::collections::{BTreeSet, HashMap};

use super::{ValueFacts, mir};
use crate::optimization::graph::index;

#[derive(Clone, Default)]
pub(super) struct CopyGroups {
    // ValueFacts::alias points straight to the representative. Singletons have no entry.
    members: HashMap<mir::LocalId, BTreeSet<mir::LocalId>>,
}

impl CopyGroups {
    pub fn assign(
        &mut self,
        facts: &mut [ValueFacts],
        local: mir::LocalId,
        source: Option<mir::LocalId>,
    ) -> Option<mir::LocalId> {
        let previous = facts[index(local)].alias;
        if source == Some(previous.unwrap_or(local)) {
            return previous;
        }
        if let Some(root) = previous {
            let members = self.members.get_mut(&root).expect("copy has a group");
            members.remove(&local);
            if members.is_empty() {
                self.members.remove(&root);
            }
        } else if let Some(members) = self.members.remove(&local) {
            self.elect(facts, members);
        }
        if let Some(root) = source {
            self.members.entry(root).or_default().insert(local);
        }
        source
    }

    fn elect(&mut self, facts: &mut [ValueFacts], mut members: BTreeSet<mir::LocalId>) {
        let root = members
            .pop_first()
            .expect("a surviving copy names the version");
        facts[index(root)].alias = None;
        if !members.is_empty() {
            for &member in &members {
                facts[index(member)].alias = Some(root);
            }
            self.members.insert(root, members);
        }
    }

    pub fn intersect(&mut self, facts: &mut [ValueFacts], other: &[ValueFacts]) -> bool {
        let mut split = Vec::new();
        self.members.retain(|&root, members| {
            let other_root = other[index(root)].alias.unwrap_or(root);
            let mut separate = HashMap::<_, BTreeSet<_>>::new();
            members.retain(|&member| {
                let here = other[index(member)].alias.unwrap_or(member);
                if here == other_root {
                    true
                } else {
                    separate.entry(here).or_default().insert(member);
                    false
                }
            });
            split.extend(separate.into_values());
            !members.is_empty()
        });
        let changed = !split.is_empty();
        for members in split {
            self.elect(facts, members);
        }
        changed
    }
}
