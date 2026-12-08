use std::collections::{BTreeMap, BTreeSet};

use crate::{
    BodyId, BodyKey, BodyLayout, Counter, IndexedRecord, InlineOrigin, Location, PositionKind,
    ProfileMap, SCHEMA,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MissingCount {
    MissingBody,
    BodyChanged,
    NotEmitted,
    UnmatchedContext,
    GeneratedContext,
    MissingRecord,
    ZeroEntry,
    InconsistentFlow,
    InvalidDifference,
    Overflow,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Count {
    Observed { value: u64, partial: bool },
    Missing(MissingCount),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Frequency {
    pub calls: u64,
    pub entries: u64,
    pub partial: bool,
}

#[derive(Debug, Default)]
pub struct Feedback {
    pub samples: Option<crate::SampleFeedback>,
    pub program: crate::ProgramSummary,
    pub copy_lengths: BTreeMap<Counter, crate::CopyLengths>,
    functions: BTreeMap<String, BTreeMap<Option<BodyKey>, Count>>,
    pub(crate) direct_calls: crate::calls::DirectCalls,
    pub receiver_coverage: Option<crate::ReceiverCoverage>,
    receiver_types: BTreeMap<crate::ReceiverLocation, BTreeMap<u64, u64>>,
    pub callable_targets: BTreeMap<crate::ReceiverLocation, crate::TargetCounts>,
    bodies: BTreeMap<BodyKey, BodyFacts>,
    body_ids: BTreeSet<BodyId>,
}

#[derive(Debug)]
struct BodyFacts {
    total: ScopeFacts,
    copies: BTreeMap<Vec<InlineOrigin>, ScopeFacts>,
}

#[derive(Debug, Default)]
struct ScopeFacts {
    positions: Vec<PositionFacts>,
}

#[derive(Clone, Copy, Debug)]
struct PositionFacts {
    count: Count,
    frequency: Result<Frequency, MissingCount>,
}

impl ScopeFacts {
    fn include(&mut self, scope: &[PositionFacts]) {
        if self.positions.is_empty() {
            self.positions.extend_from_slice(scope);
        } else {
            for (total, next) in self.positions.iter_mut().zip(scope) {
                total.count = add_count(total.count, next.count);
                total.frequency = add_frequency(total.frequency, next.frequency);
            }
        }
    }

    fn at(&self, position: u32) -> Result<&PositionFacts, MissingCount> {
        self.positions
            .get(position as usize)
            .ok_or(MissingCount::NotEmitted)
    }
}

impl PositionFacts {
    fn paired(count: Count, entry: Count, kind: PositionKind) -> Self {
        let frequency = match (kind, count, entry) {
            (
                PositionKind::Call | PositionKind::Block,
                Count::Observed { value: calls, .. },
                Count::Observed { value: entries, .. },
            ) => {
                if entries == 0 && calls != 0 {
                    Err(MissingCount::InconsistentFlow)
                } else {
                    Ok(Frequency {
                        calls,
                        entries,
                        partial: false,
                    })
                }
            }
            (PositionKind::Call | PositionKind::Block, Count::Missing(reason), _)
            | (PositionKind::Call | PositionKind::Block, _, Count::Missing(reason)) => Err(reason),
            _ => Err(MissingCount::NotEmitted),
        };
        Self { count, frequency }
    }

    fn frequency(&self) -> Result<Frequency, MissingCount> {
        let frequency = self.frequency?;
        if frequency.entries == 0 {
            return Err(MissingCount::ZeroEntry);
        }
        Ok(frequency)
    }
}

impl Feedback {
    pub fn from_samples(index: crate::SampleIndex) -> Result<Self, String> {
        Ok(Self {
            samples: Some(crate::SampleFeedback::new(index)?),
            ..Self::default()
        })
    }

    /// Decode the Scoop map boundary once. Duplicate ODR maps do not count an
    /// indexed record twice; conflicting layouts are malformed input.
    pub fn from_records(
        target: &str,
        maps: &[ProfileMap],
        records: &[IndexedRecord],
    ) -> Result<Self, String> {
        let mut layouts = BTreeMap::<BodyKey, &BodyLayout>::new();
        let mut physical = BTreeMap::new();
        for map in maps {
            if map.schema != SCHEMA || map.target != target {
                return Err("profile map schema or target does not match".into());
            }
            for body in &map.bodies {
                if body.positions.is_empty()
                    || body.positions[0].kind != PositionKind::Entry
                    || body.positions[1..]
                        .iter()
                        .any(|position| position.kind == PositionKind::Entry)
                {
                    return Err("profile body must have exactly one entry at position zero".into());
                }
                if let Some(previous) = layouts.insert(body.key, body)
                    && previous.positions != body.positions
                {
                    return Err("conflicting logical profile layouts".into());
                }
            }
            for record in &map.records {
                if let Some(previous) = physical.insert((&record.name, record.hash), record)
                    && previous != record
                {
                    return Err("conflicting physical profile layouts".into());
                }
            }
        }
        let location_kind = |location: Location| {
            layouts
                .get(&location.body)
                .and_then(|body| body.positions.get(location.position as usize))
                .map(|position| position.kind)
                .ok_or_else(|| "profile counter references an unknown logical position".to_string())
        };
        for receiver in maps
            .iter()
            .filter_map(|map| map.receivers.as_ref())
            .flat_map(|map| &map.sites)
        {
            if let Some(call) = &receiver.call {
                if location_kind(call.location)? != PositionKind::Call {
                    return Err("receiver site does not reference a call".into());
                }
                for origin in &call.inlined_at {
                    if let InlineOrigin::Call(site) = origin
                        && location_kind(*site)? != PositionKind::Call
                    {
                        return Err("receiver inline origin does not reference a call".into());
                    }
                }
            }
        }
        let mut indexed = BTreeMap::new();
        for record in records {
            if indexed
                .insert((record.name.as_slice(), record.hash), record)
                .is_some()
            {
                return Err("duplicate indexed profile record".into());
            }
        }
        let mut blocks = crate::summary::BlockHistogram::default();
        let mut result = Self {
            samples: None,
            program: Default::default(),
            copy_lengths: BTreeMap::new(),
            functions: BTreeMap::new(),
            direct_calls: Default::default(),
            receiver_coverage: None,
            receiver_types: BTreeMap::new(),
            callable_targets: BTreeMap::new(),
            body_ids: layouts.keys().map(|key| key.body).collect(),
            bodies: layouts
                .keys()
                .map(|&key| {
                    (
                        key,
                        BodyFacts {
                            total: ScopeFacts::default(),
                            copies: BTreeMap::new(),
                        },
                    )
                })
                .collect(),
        };
        for ((name, hash), record) in physical {
            let raw = indexed.get(&(name.as_bytes(), hash)).copied();
            let counts = raw.map(|r| &r.counts);
            let slot_count = record.validate_slots()?;
            if counts.is_some_and(|counts| counts.len() != slot_count) {
                return Err("indexed counter count does not match the physical layout".into());
            }
            if record
                .owner
                .is_some_and(|owner| !layouts.contains_key(&owner))
            {
                return Err("physical function references an unknown body layout".into());
            }
            if record.copy_sites.windows(2).any(|pair| pair[0] >= pair[1])
                || raw.is_some_and(|r| r.memop_sizes.len() > record.copy_sites.len())
            {
                return Err("invalid memory size site layout".into());
            }
            for (i, &index) in record.copy_sites.iter().enumerate() {
                let site = record
                    .counters
                    .get(index as usize)
                    .ok_or("memory size site outside physical record")?;
                if location_kind(site.location)? != PositionKind::ByteCopy {
                    return Err("memory size site does not reference a byte copy".into());
                }
                let total = counts.map_or(Count::Missing(MissingCount::MissingRecord), |slots| {
                    record.read_counter(index, slots)
                });
                result
                    .copy_lengths
                    .entry(site.clone())
                    .or_default()
                    .include(total, raw.and_then(|r| r.memop_sizes.get(i)))?;
            }
            let entry = result
                .functions
                .entry(name.clone())
                .or_default()
                .entry(record.owner)
                .or_insert(Count::Missing(MissingCount::MissingRecord));
            if let Some(counts) = counts {
                let incoming = record.read_counter(record.entry_counter, counts);
                *entry = match *entry {
                    Count::Missing(MissingCount::MissingRecord) => incoming,
                    previous => add_count(previous, incoming),
                };
                for index in &record.block_counters {
                    blocks.add(
                        index.and_then(|i| match record.read_counter(i, counts) {
                            Count::Observed { value, .. } => Some(value),
                            Count::Missing(_) => None,
                        }),
                        *index == Some(record.entry_counter),
                    );
                }
            }
            for (&position, &target) in &record.direct_calls {
                let site = record
                    .counters
                    .get(position as usize)
                    .ok_or("direct call outside physical profile record")?;
                if location_kind(site.location)? != PositionKind::Call {
                    return Err("direct call does not reference a call position".into());
                }
                if let (Some(caller), Some(counts)) = (record.owner, counts)
                    && site
                        .inlined_at
                        .iter()
                        .all(|origin| matches!(origin, InlineOrigin::Call(_)))
                {
                    result.direct_calls.record(
                        caller,
                        site,
                        target,
                        record.read_counter(position, counts),
                    );
                }
            }
            // Pair entries and calls inside the same actual inline copy in
            // this physical record before adding any counts across records.
            let mut scopes = BTreeMap::<_, BTreeMap<u32, Count>>::new();
            for (index, counter) in record.counters.iter().enumerate() {
                location_kind(counter.location)?;
                for site in &counter.inlined_at {
                    if let crate::InlineOrigin::Call(site) = site
                        && location_kind(*site)? != PositionKind::Call
                    {
                        return Err("profile inline origin is not a call position".into());
                    }
                }
                let count = counts.map_or(Count::Missing(MissingCount::MissingRecord), |counts| {
                    record.sources[index].read(counts)
                });
                let scope = scopes
                    .entry((counter.location.body, &counter.inlined_at))
                    .or_default();
                if scope.insert(counter.location.position, count).is_some() {
                    return Err("duplicate logical counter in one physical scope".into());
                }
            }
            for ((body, path), scope) in scopes {
                let count_at = |position| {
                    scope
                        .get(&position)
                        .copied()
                        .unwrap_or(Count::Missing(MissingCount::NotEmitted))
                };
                let entry = count_at(0);
                let facts = layouts[&body]
                    .positions
                    .iter()
                    .enumerate()
                    .map(|(index, position)| {
                        let index = u32::try_from(index)
                            .map_err(|_| "too many logical profile positions")?;
                        Ok(PositionFacts::paired(count_at(index), entry, position.kind))
                    })
                    .collect::<Result<Vec<_>, &str>>()?;
                let body_facts = result.bodies.get_mut(&body).unwrap();
                body_facts.total.include(&facts);
                // Generated ordinals identify copies only within the training record.
                if path
                    .iter()
                    .all(|origin| matches!(origin, InlineOrigin::Call(_)))
                {
                    body_facts
                        .copies
                        .entry(path.clone())
                        .or_default()
                        .include(&facts);
                }
            }
        }
        let mut program = blocks.finish();
        for (_, _, count) in result.physical_functions() {
            if let Count::Observed { value, .. } = count {
                program.measured_functions += 1;
                program.max_function_count = program.max_function_count.max(value);
            }
        }
        result.program = program;
        Ok(result)
    }

    pub fn with_receivers(mut self, data: crate::ReceiverData) -> Result<Self, String> {
        self.receiver_coverage = Some(crate::ReceiverCoverage {
            observed_sites: data.sites.len(),
            observed_callable_sites: data.callables.len(),
            unmapped_callable_observations: data
                .callables
                .iter()
                .map(|site| u128::from(site.counts.unmapped))
                .sum(),
            missing_observations: data.missing_observations,
            ambiguous_observations: data.ambiguous_observations,
        });
        for site in data.callables {
            if site.counts.bodies.values().any(|n| *n == 0)
                || (site.counts.bodies.is_empty() && site.counts.unmapped == 0)
            {
                return Err("invalid callable target counts".into());
            }
            if self
                .callable_targets
                .insert(site.location, site.counts)
                .is_some()
            {
                return Err("duplicate callable target distribution".into());
            }
        }
        for site in data.sites {
            if site.types.is_empty() || site.types.iter().any(|(&id, &count)| id == 0 || count == 0)
            {
                return Err("invalid receiver type or count".into());
            }
            if self
                .receiver_types
                .insert(site.location, site.types)
                .is_some()
            {
                return Err("duplicate receiver distribution".into());
            }
        }
        Ok(self)
    }

    pub fn receiver_types(
        &self,
        location: &crate::ReceiverLocation,
    ) -> Option<&BTreeMap<u64, u64>> {
        self.receiver_types.get(location)
    }

    pub fn count(&self, location: Location) -> Count {
        self.body(location.body)
            .and_then(|body| body.total.at(location.position))
            .map_or_else(Count::Missing, |position| position.count)
    }

    pub fn frequency(&self, location: Location) -> Result<Frequency, MissingCount> {
        self.body(location.body)?
            .total
            .at(location.position)?
            .frequency()
    }

    /// Optimization decisions query the precise inline copy that will execute.
    /// Scope totals remain available separately for the coverage summary.
    pub fn scoped_frequency(&self, counter: &Counter) -> Result<Frequency, MissingCount> {
        self.scoped_position(counter)?.frequency()
    }

    pub fn scoped_activity(&self, counter: &Counter) -> (Count, Result<Frequency, MissingCount>) {
        match self.scoped_position(counter) {
            Ok(position) => (position.count, position.frequency()),
            Err(reason) => (Count::Missing(reason), Err(reason)),
        }
    }

    pub fn physical_functions(&self) -> impl Iterator<Item = (&str, Option<BodyKey>, Count)> + '_ {
        self.functions.iter().flat_map(|(symbol, bodies)| {
            bodies
                .iter()
                .map(move |(body, count)| (symbol.as_str(), *body, *count))
        })
    }

    pub fn scoped_count(&self, counter: &Counter) -> Count {
        self.scoped_position(counter)
            .map_or_else(Count::Missing, |position| position.count)
    }

    fn scoped_position(&self, counter: &Counter) -> Result<&PositionFacts, MissingCount> {
        let body = self.body(counter.location.body)?;
        let scope = body.copies.get(&counter.inlined_at).ok_or_else(|| {
            for origin in &counter.inlined_at {
                match origin {
                    InlineOrigin::Generated(_) => return MissingCount::GeneratedContext,
                    InlineOrigin::Call(site) if !self.bodies.contains_key(&site.body) => {
                        return self.missing_body(site.body.body);
                    }
                    InlineOrigin::Call(_) => {}
                }
            }
            MissingCount::UnmatchedContext
        })?;
        scope.at(counter.location.position)
    }

    fn body(&self, key: BodyKey) -> Result<&BodyFacts, MissingCount> {
        self.bodies
            .get(&key)
            .ok_or_else(|| self.missing_body(key.body))
    }

    fn missing_body(&self, body: BodyId) -> MissingCount {
        if self.body_ids.contains(&body) {
            MissingCount::BodyChanged
        } else {
            MissingCount::MissingBody
        }
    }
}

fn add_frequency(
    left: Result<Frequency, MissingCount>,
    right: Result<Frequency, MissingCount>,
) -> Result<Frequency, MissingCount> {
    let (left, right) = match (left, right) {
        (Err(reason @ (MissingCount::Overflow | MissingCount::InconsistentFlow)), _)
        | (_, Err(reason @ (MissingCount::Overflow | MissingCount::InconsistentFlow))) => {
            return Err(reason);
        }
        (Ok(mut frequency), Err(_)) | (Err(_), Ok(mut frequency)) => {
            frequency.partial = true;
            return Ok(frequency);
        }
        (Err(reason), Err(_)) => return Err(reason),
        (Ok(left), Ok(right)) => (left, right),
    };
    Ok(Frequency {
        calls: left
            .calls
            .checked_add(right.calls)
            .ok_or(MissingCount::Overflow)?,
        entries: left
            .entries
            .checked_add(right.entries)
            .ok_or(MissingCount::Overflow)?,
        partial: left.partial || right.partial,
    })
}

pub(crate) fn add_count(left: Count, right: Count) -> Count {
    match (left, right) {
        (Count::Missing(MissingCount::Overflow), _)
        | (_, Count::Missing(MissingCount::Overflow)) => Count::Missing(MissingCount::Overflow),
        (
            Count::Observed {
                value: left,
                partial: a,
            },
            Count::Observed {
                value: right,
                partial: b,
            },
        ) => left
            .checked_add(right)
            .map(|value| Count::Observed {
                value,
                partial: a || b,
            })
            .unwrap_or(Count::Missing(MissingCount::Overflow)),
        (Count::Observed { value, .. }, Count::Missing(_))
        | (Count::Missing(_), Count::Observed { value, .. }) => Count::Observed {
            value,
            partial: true,
        },
        (Count::Missing(reason), _) => Count::Missing(reason),
    }
}
