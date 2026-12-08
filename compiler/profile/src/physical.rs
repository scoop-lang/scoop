//! Physical increments and exact reconstructions for one emitted callable.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{BodyKey, Count, Counter, MissingCount, Record};

pub enum BlockObservation<'a> {
    Entry,
    Counter(&'a Counter),
    Unavailable,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Relation {
    Alias(Counter),
    Difference {
        total: Counter,
        edge: Counter,
    },
    Flow {
        add: Vec<Counter>,
        subtract: Vec<Counter>,
    },
}

#[derive(Clone, Debug)]
pub struct Observation {
    /// Increment emitted at this instruction, independent of the slot's identity.
    pub step: std::num::NonZeroU32,
    pub counter: Counter,
    pub relation: Option<Box<Relation>>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum CounterSource {
    Increment(u32),
    Alias(u32),
    Difference { total: u32, edge: u32 },
    Flow { add: Vec<u32>, subtract: Vec<u32> },
}

impl CounterSource {
    pub(crate) fn read(&self, slots: &[u64]) -> Count {
        let value = match *self {
            Self::Increment(i) | Self::Alias(i) => Some(slots[i as usize]),
            Self::Difference { total, edge } => {
                slots[total as usize].checked_sub(slots[edge as usize])
            }
            Self::Flow {
                ref add,
                ref subtract,
            } => {
                let sum = |indices: &[u32]| {
                    indices
                        .iter()
                        .map(|&i| u128::from(slots[i as usize]))
                        .sum::<u128>()
                };
                let Some(difference) = sum(add).checked_sub(sum(subtract)) else {
                    return Count::Missing(MissingCount::InconsistentFlow);
                };
                let Ok(count) = u64::try_from(difference) else {
                    return Count::Missing(MissingCount::Overflow);
                };
                Some(count)
            }
        };
        value.map_or(Count::Missing(MissingCount::InvalidDifference), |value| {
            Count::Observed {
                value,
                partial: false,
            }
        })
    }

    pub(crate) fn hash(&self, hash: &mut scoop_wire::CanonicalHashStream) {
        let (tag, a, b) = match *self {
            Self::Increment(a) => (0, a, 0),
            Self::Alias(a) => (1, a, 0),
            Self::Difference { total, edge } => (2, total, edge),
            Self::Flow {
                ref add,
                ref subtract,
            } => {
                hash.update_raw(&[3]);
                for terms in [add, subtract] {
                    hash.update_raw(&(terms.len() as u64).to_le_bytes());
                    for slot in terms {
                        hash.update_raw(&slot.to_le_bytes());
                    }
                }
                return;
            }
        };
        hash.update_raw(&[tag]);
        hash.update_raw(&a.to_le_bytes());
        hash.update_raw(&b.to_le_bytes());
    }
}

impl Record {
    pub fn from_observations<'a>(
        name: String,
        owner: Option<BodyKey>,
        entry: Option<&Counter>,
        observations: impl IntoIterator<Item = Observation>,
        blocks: impl IntoIterator<Item = BlockObservation<'a>>,
        calls: impl IntoIterator<Item = (&'a Counter, crate::BodyId)>,
    ) -> Self {
        let mut relations = BTreeMap::new();
        for Observation {
            counter, relation, ..
        } in observations
        {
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
            Some(Relation::Flow { add, subtract }) => add.iter().chain(subtract).all(direct),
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
                        Relation::Flow { add, subtract } => CounterSource::Flow {
                            add: add.iter().map(|c| slots[c]).collect(),
                            subtract: subtract.iter().map(|c| slots[c]).collect(),
                        },
                    }
                }
            })
            .collect();
        let counters: Vec<_> = relations.into_keys().collect();
        let index = |c: &Counter| {
            let n = counters
                .binary_search(c)
                .expect("an observation belongs to its record");
            u32::try_from(n).expect("profile position indices fit u32")
        };
        let entry_counter = entry.map(&index).unwrap_or_else(|| {
            counters
                .len()
                .try_into()
                .expect("profile position indices fit u32")
        });
        let block_counters = blocks
            .into_iter()
            .map(|block| match block {
                BlockObservation::Entry => Some(entry_counter),
                BlockObservation::Counter(c) => Some(index(c)),
                BlockObservation::Unavailable => None,
            })
            .collect();
        let direct_calls = calls
            .into_iter()
            .filter_map(|(site, callee)| {
                counters
                    .binary_search(site)
                    .ok()
                    .map(|index| (index as u32, callee))
            })
            .collect();
        Self::with_layout(
            name,
            counters,
            sources,
            owner,
            entry_counter,
            block_counters,
            direct_calls,
        )
    }

    pub fn with_copy_sites<'a>(mut self, sites: impl Iterator<Item = &'a Counter>) -> Self {
        self.copy_sites = sites
            .map(|site| {
                self.counters
                    .binary_search(site)
                    .expect("a size site has an execution counter") as u32
            })
            .collect();
        self.copy_sites.sort_unstable();
        self.copy_sites.dedup();
        if !self.copy_sites.is_empty() {
            let mut hash = scoop_wire::CanonicalHashStream::new();
            hash.update_raw(b"scoop-memop-sizes");
            hash.update_raw(&self.hash.to_le_bytes());
            for index in &self.copy_sites {
                hash.update_raw(&index.to_le_bytes());
            }
            self.hash = u64::from_le_bytes(hash.finalize().as_array()[..8].try_into().unwrap());
        }
        self
    }

    pub fn has_dedicated_entry(&self) -> bool {
        self.entry_counter as usize == self.counters.len()
    }

    pub fn physical_count(&self) -> usize {
        self.sources
            .iter()
            .filter(|s| matches!(s, CounterSource::Increment(_)))
            .count()
            + usize::from(self.has_dedicated_entry())
    }

    /// Called after validating the map and the complete indexed slot vector.
    pub(crate) fn read_counter(&self, index: u32, slots: &[u64]) -> Count {
        match self.sources.get(index as usize) {
            Some(source) => source.read(slots),
            None => Count::Observed {
                value: *slots.last().expect("dedicated function entry slot"),
                partial: false,
            },
        }
    }

    pub(crate) fn validate_slots(&self) -> Result<usize, String> {
        if self.counters.len() != self.sources.len() {
            return Err("physical profile record needs a source for every logical counter".into());
        }
        let count = self.physical_count();
        if self.entry_counter as usize > self.counters.len() {
            return Err("entry counter outside physical profile record".into());
        }
        let dedicated = usize::from(self.has_dedicated_entry());
        let mut block_positions = vec![false; self.counters.len() + dedicated];
        for &index in self.block_counters.iter().flatten() {
            let seen = block_positions
                .get_mut(index as usize)
                .ok_or("block counter outside physical profile record")?;
            if std::mem::replace(seen, true) {
                return Err("one profile position represents multiple physical blocks".into());
            }
        }
        let mut owners = vec![None; count - dedicated];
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
                CounterSource::Flow {
                    ref add,
                    ref subtract,
                } => {
                    if add.is_empty() {
                        return Err("empty positive flow terms".into());
                    }
                    for &i in add.iter().chain(subtract) {
                        check(i)?;
                    }
                }
            }
        }
        Ok(count)
    }
}
