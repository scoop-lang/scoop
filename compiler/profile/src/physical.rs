//! Physical increments and exact reconstructions for one emitted callable.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{Count, Counter, MissingCount, Record};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Relation {
    Alias(Counter),
    Difference { total: Counter, edge: Counter },
}

#[derive(Clone, Debug)]
pub struct Observation {
    pub counter: Counter,
    pub relation: Option<Box<Relation>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum CounterSource {
    Increment(u32),
    Alias(u32),
    Difference { total: u32, edge: u32 },
}

impl CounterSource {
    pub(crate) fn read(self, slots: &[u64]) -> Count {
        let value = match self {
            Self::Increment(i) | Self::Alias(i) => Some(slots[i as usize]),
            Self::Difference { total, edge } => {
                slots[total as usize].checked_sub(slots[edge as usize])
            }
        };
        value.map_or(Count::Missing(MissingCount::InvalidDifference), |value| {
            Count::Observed {
                value,
                partial: false,
            }
        })
    }

    pub(crate) fn hash(self, hash: &mut scoop_wire::CanonicalHashStream) {
        let (tag, a, b) = match self {
            Self::Increment(a) => (0, a, 0),
            Self::Alias(a) => (1, a, 0),
            Self::Difference { total, edge } => (2, total, edge),
        };
        hash.update_raw(&[tag]);
        hash.update_raw(&a.to_le_bytes());
        hash.update_raw(&b.to_le_bytes());
    }
}

impl Record {
    pub fn from_observations<'a>(
        name: String,
        observations: impl IntoIterator<Item = Observation>,
        blocks: impl IntoIterator<Item = Option<&'a Counter>>,
    ) -> Self {
        let mut relations = BTreeMap::new();
        for Observation { counter, relation } in observations {
            relations
                .entry(counter)
                .and_modify(|old| {
                    if *old != relation {
                        *old = None;
                    }
                })
                .or_insert(relation);
        }
        // Lowering can remove an unreachable MIR observation. Keep a direct
        // increment at any surviving position that depended on its slot.
        let direct = |c: &Counter| matches!(relations.get(c), Some(None));
        let available = |relation: &Option<Box<Relation>>| match relation.as_deref() {
            Some(Relation::Alias(c)) => direct(c),
            Some(Relation::Difference { total, edge }) => direct(total) && direct(edge),
            None => false,
        };
        let slots: BTreeMap<_, _> = relations
            .iter()
            .filter(|(_, r)| !available(r))
            .enumerate()
            .map(|(i, (c, _))| (c, u32::try_from(i).expect("physical profile slots fit u32")))
            .collect();
        let sources = relations
            .iter()
            .map(|(c, r)| {
                if let Some(&slot) = slots.get(c) {
                    CounterSource::Increment(slot)
                } else {
                    match r.as_deref().expect("derived observation") {
                        Relation::Alias(direct) => CounterSource::Alias(slots[direct]),
                        Relation::Difference { total, edge } => CounterSource::Difference {
                            total: slots[total],
                            edge: slots[edge],
                        },
                    }
                }
            })
            .collect();
        let counters: Vec<_> = relations.into_keys().collect();
        let block_counters = blocks
            .into_iter()
            .map(|counter| {
                counter.map(|c| {
                    let index = counters
                        .binary_search(c)
                        .expect("a block observation is in its record");
                    u32::try_from(index).expect("profile position indices fit u32")
                })
            })
            .collect();
        Self::with_layout(name, counters, sources, block_counters)
    }

    pub fn physical_count(&self) -> usize {
        self.sources
            .iter()
            .filter(|s| matches!(s, CounterSource::Increment(_)))
            .count()
    }

    pub(crate) fn validate_slots(&self) -> Result<usize, String> {
        if self.counters.len() != self.sources.len() || self.counters.is_empty() {
            return Err("physical profile record needs a source for every logical counter".into());
        }
        let count = self.physical_count();
        let mut block_positions = vec![false; self.counters.len()];
        for &index in self.block_counters.iter().flatten() {
            let seen = block_positions
                .get_mut(index as usize)
                .ok_or("block counter outside physical profile record")?;
            if std::mem::replace(seen, true) {
                return Err("one profile position represents multiple physical blocks".into());
            }
        }
        let mut owners = vec![None; count];
        for (counter, source) in self.counters.iter().zip(&self.sources) {
            if let CounterSource::Increment(i) = *source {
                let slot = owners
                    .get_mut(i as usize)
                    .ok_or("profile increment slot out of range")?;
                if slot.replace(counter).is_some() {
                    return Err("duplicate physical profile slot".into());
                }
            }
        }
        for (counter, source) in self.counters.iter().zip(&self.sources) {
            let check = |i: u32| {
                owners
                    .get(i as usize)
                    .and_then(|v| *v)
                    .filter(|owner| {
                        owner.location.body == counter.location.body
                            && owner.inlined_at == counter.inlined_at
                    })
                    .ok_or("derived profile slot out of range or in another inline context")
            };
            match *source {
                CounterSource::Increment(_) => {}
                CounterSource::Alias(i) => {
                    check(i)?;
                }
                CounterSource::Difference { total, edge } => {
                    check(total)?;
                    check(edge)?;
                }
            }
        }
        Ok(count)
    }
}
