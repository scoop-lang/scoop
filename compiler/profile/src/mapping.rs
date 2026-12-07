use serde::{Deserialize, Serialize};

use crate::{BodyId, Fingerprint};

pub const SCHEMA: u32 = 5;

/// A logical body and the exact pre-optimization body/layout being measured.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BodyKey {
    pub body: BodyId,
    pub fingerprint: Fingerprint,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PositionKind {
    Entry,
    Block,
    Call,
    ThenEdge,
    ElseEdge,
    SwitchDefault,
    SwitchCase(u64),
    ByteCopy,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Position {
    pub kind: PositionKind,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BodyLayout {
    pub key: BodyKey,
    /// Human-readable only; matching always uses key and position.
    pub name: String,
    /// Position zero is the unique logical entry.
    pub positions: Vec<Position>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Location {
    pub body: BodyKey,
    pub position: u32,
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InlineOrigin {
    Call(Location),
    /// A compiler-created call after logical positions were established.
    /// This ordinal distinguishes physical copies within their owning record;
    /// it is never used to match a logical position across builds.
    Generated(u32),
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Counter {
    pub location: Location,
    /// Outermost first. Empty for an out-of-line body. This records actual
    /// copies so a call and its entry can be aggregated over the same scope.
    pub inlined_at: Vec<InlineOrigin>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub name: String,
    pub hash: u64,
    pub counters: Vec<Counter>,
    pub sources: Vec<crate::CounterSource>,
    /// The training machine body, when associated with a logical layout.
    pub owner: Option<BodyKey>,
    /// A logical counter index, or counters.len() for a dedicated entry slot.
    pub entry_counter: u32,
    /// One representative counter per reachable, non-forwarding machine block.
    pub block_counters: Vec<Option<u32>>,
    /// Logical positions at which a distinct direct Scoop call was emitted.
    pub direct_calls: std::collections::BTreeMap<u32, BodyId>,
    /// Counter indices in the order of the LLVM memory-size value sites.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub copy_sites: Vec<u32>,
}

impl Record {
    /// Assign one slot to each retained logical location and actual inline
    /// scope. Repeated increments of that same location share the slot.
    pub fn new(name: String, owner: BodyKey, mut counters: Vec<Counter>) -> Self {
        counters.sort();
        counters.dedup();
        let sources = (0..counters.len())
            .map(|i| {
                crate::CounterSource::Increment(u32::try_from(i).expect("profile slots fit u32"))
            })
            .collect();
        let entry = counters
            .iter()
            .position(|c| {
                c.location.body == owner && c.location.position == 0 && c.inlined_at.is_empty()
            })
            .unwrap_or(counters.len());
        Self::with_layout(
            name,
            counters,
            sources,
            Some(owner),
            entry.try_into().expect("profile positions fit u32"),
            Vec::new(),
            Default::default(),
        )
    }

    pub(crate) fn with_layout(
        name: String,
        counters: Vec<Counter>,
        sources: Vec<crate::CounterSource>,
        owner: Option<BodyKey>,
        entry_counter: u32,
        block_counters: Vec<Option<u32>>,
        direct_calls: std::collections::BTreeMap<u32, BodyId>,
    ) -> Self {
        let mut hash = scoop_wire::CanonicalHashStream::new();
        hash.update_raw(b"scoop-physical-profile-v5");
        hash.update_raw(&[u8::from(owner.is_some())]);
        if let Some(owner) = owner {
            hash_location(
                &mut hash,
                Location {
                    body: owner,
                    position: 0,
                },
            );
        }
        hash.update_raw(&entry_counter.to_le_bytes());
        hash.update_raw(&(counters.len() as u64).to_le_bytes());
        for (counter, source) in counters.iter().zip(&sources) {
            source.hash(&mut hash);
            hash_location(&mut hash, counter.location);
            hash.update_raw(&(counter.inlined_at.len() as u64).to_le_bytes());
            for origin in &counter.inlined_at {
                match origin {
                    InlineOrigin::Call(site) => {
                        hash.update_raw(&[0]);
                        hash_location(&mut hash, *site);
                    }
                    InlineOrigin::Generated(copy) => {
                        hash.update_raw(&[1]);
                        hash.update_raw(&copy.to_le_bytes());
                    }
                }
            }
        }
        hash.update_raw(&(block_counters.len() as u64).to_le_bytes());
        for index in &block_counters {
            hash.update_raw(&index.map_or(0, |i| u64::from(i) + 1).to_le_bytes());
        }
        hash.update_raw(&(direct_calls.len() as u64).to_le_bytes());
        for (position, callee) in &direct_calls {
            hash.update_raw(&position.to_le_bytes());
            hash.update_raw(callee.as_array());
        }
        let hash = hash.finalize();
        let hash = u64::from_le_bytes(
            hash.as_array()[..8]
                .try_into()
                .expect("layout hash contains eight bytes"),
        );
        Self {
            name,
            hash,
            counters,
            sources,
            owner,
            entry_counter,
            block_counters,
            direct_calls,
            copy_sites: Vec::new(),
        }
    }
}

fn hash_location(hash: &mut scoop_wire::CanonicalHashStream, location: Location) {
    hash.update_raw(location.body.body.as_array());
    hash.update_raw(location.body.fingerprint.as_array());
    hash.update_raw(&location.position.to_le_bytes());
}

/// Measured edges stay associated with their case value across CFG rewrites.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SwitchEdges<T> {
    pub otherwise: T,
    pub cases: std::collections::BTreeMap<u64, T>,
}

impl<T> SwitchEdges<T> {
    pub fn ordered(&self, cases: impl ExactSizeIterator<Item = u64>) -> Option<Vec<&T>> {
        if cases.len() != self.cases.len() {
            return None;
        }
        std::iter::once(Some(&self.otherwise))
            .chain(cases.map(|bits| self.cases.get(&bits)))
            .collect()
    }
}

impl SwitchEdges<u64> {
    pub fn weights(self) -> Option<SwitchEdges<u32>> {
        let max = self.cases.values().copied().fold(self.otherwise, u64::max);
        let divisor = std::num::NonZeroU64::new(max.div_ceil(u64::from(u32::MAX)))?;
        let scale = |value: u64| value.div_ceil(divisor.get()).max(1) as u32;
        Some(SwitchEdges {
            otherwise: scale(self.otherwise),
            cases: self
                .cases
                .into_iter()
                .map(|(bits, count)| (bits, scale(count)))
                .collect(),
        })
    }
}

/// The complete logical layouts and the counters that actually survived.
/// A logical position absent from records is unavailable, not observed zero.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileMap {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receivers: Option<crate::ReceiverMap>,
    pub schema: u32,
    pub target: String,
    pub bodies: Vec<BodyLayout>,
    pub records: Vec<Record>,
}

/// Portable relative references written by the PGO command.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileIndex {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receivers: Option<String>,
    pub schema: u32,
    pub target: String,
    pub counts: String,
    pub maps: Vec<String>,
}

/// LLVM names are bytes. Only a Scoop record map assigns logical identities.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IndexedRecord {
    pub name: Vec<u8>,
    pub hash: u64,
    pub counts: Vec<u64>,
    pub memop_sizes: Vec<std::collections::BTreeMap<u64, u64>>,
}
