//! Sparse effect relations. A row maps a single input element either to
//! itself (a pass range), to a fixed set (an emission), or both. Arbitrary
//! inputs follow by union. Facts covered by other facts are retained while
//! solving a recursive component. Only stable boundaries discard them.

use std::collections::BTreeMap;

mod fixed;
mod inference;
mod interface;
pub use fixed::Fixed;
pub use inference::{InferenceError, infer};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Stable,
    Recursive,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Condition<L, P> {
    unconditional: bool,
    hits: BTreeMap<P, Fixed<L>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Row<L, P> {
    constant: Fixed<L>,
    pass: BTreeMap<P, Fixed<L>>,
    // Per parameter, group disjoint input ranges by the complete set
    // emitted on each range. The keys are outputs, the values triggers.
    emit: BTreeMap<P, BTreeMap<Fixed<L>, Fixed<L>>>,
}

impl<L, P> Default for Row<L, P> {
    fn default() -> Self {
        Self {
            constant: Fixed::default(),
            pass: BTreeMap::new(),
            emit: BTreeMap::new(),
        }
    }
}

impl<L, P> Default for Condition<L, P> {
    fn default() -> Self {
        Self {
            unconditional: false,
            hits: BTreeMap::new(),
        }
    }
}

fn add_range<L: Clone + Ord, K: Ord>(map: &mut BTreeMap<K, Fixed<L>>, key: K, range: Fixed<L>) {
    if !range.is_empty() {
        map.entry(key)
            .and_modify(|r| *r = r.union(&range))
            .or_insert(range);
    }
}

/// Refine only the parts where a new fact changes the current partition.
/// Equal results share a range even when discovered in a different order.
fn overlay<L: Clone + Ord, K: Ord>(
    groups: &mut BTreeMap<K, Fixed<L>>,
    mut range: Fixed<L>,
    value: K,
    join: impl Fn(&K, &K) -> K,
) {
    let mut updates = Vec::new();
    groups.retain(|existing, domain| {
        if range.is_empty() || existing == &value {
            return true;
        }
        let common = domain.intersect(&range);
        if !common.is_empty() {
            range = range.minus(&common);
            *domain = domain.minus(&common);
            updates.push((join(existing, &value), common));
        }
        !domain.is_empty()
    });
    for (key, part) in updates {
        add_range(groups, key, part);
    }
    add_range(groups, value, range);
}

impl<L: Clone + Ord, P: Clone + Ord> Condition<L, P> {
    pub fn never() -> Self {
        Self::default()
    }

    pub fn always() -> Self {
        Self {
            unconditional: true,
            ..Self::default()
        }
    }

    pub fn is_never(&self) -> bool {
        !self.unconditional && self.hits.is_empty()
    }

    pub fn is_always(&self) -> bool {
        self.unconditional
    }

    pub fn or(&self, other: &Self) -> Self {
        let mut result = self.clone();
        result.unconditional |= other.unconditional;
        for (p, mask) in &other.hits {
            add_range(&mut result.hits, p.clone(), mask.clone());
        }
        result
    }

    pub fn implies(&self, other: &Self) -> bool {
        other.unconditional
            || (!self.unconditional
                && self.hits.iter().all(|(p, trigger)| {
                    other
                        .hits
                        .get(p)
                        .is_some_and(|range| trigger.is_subset(range))
                }))
    }

    pub fn stable(&self) -> Self {
        if self.unconditional {
            Self::always()
        } else {
            self.clone()
        }
    }

    pub fn gate(&self, outer: &Self, mode: Mode) -> Self {
        match mode {
            Mode::Stable => {
                if outer.implies(self) {
                    outer.stable()
                } else {
                    self.stable()
                }
            }
            Mode::Recursive if outer.is_never() => Self::never(),
            Mode::Recursive if self.unconditional => {
                // Each pair of nonconstant input regions is either equal or
                // incomparable. In both cases it contributes the inner one.
                let mut result = self.clone();
                result.unconditional = false;
                result.or(outer)
            }
            Mode::Recursive => self.clone(),
        }
    }

    pub fn substitute(&self, args: &BTreeMap<P, Row<L, P>>) -> Self {
        let mut result = Self {
            unconditional: self.unconditional,
            ..Self::default()
        };
        for (p, trigger) in &self.hits {
            if let Some(row) = args.get(p) {
                result = result.or(&row.hits(trigger));
            } else {
                add_range(&mut result.hits, p.clone(), trigger.clone());
            }
        }
        result
    }

    fn emit(&self, output: &Fixed<L>) -> Row<L, P> {
        let mut row = if self.unconditional {
            Row::fixed(output.clone())
        } else {
            Row::empty()
        };
        for (p, trigger) in &self.hits {
            row.add_emit(p, trigger.clone(), output.clone());
        }
        row
    }
}

impl<L: Clone + Ord, P: Clone + Ord> Row<L, P> {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn all() -> Self {
        Self::fixed(Fixed::all())
    }

    pub fn fixed(constant: Fixed<L>) -> Self {
        Self {
            constant,
            ..Self::default()
        }
    }

    pub fn param(p: P) -> Self {
        Self {
            pass: BTreeMap::from([(p, Fixed::all())]),
            ..Self::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.constant.is_empty() && self.pass.is_empty() && self.emit.is_empty()
    }

    fn add_emit(&mut self, p: &P, trigger: Fixed<L>, output: Fixed<L>) {
        if trigger.is_empty() || output.is_empty() {
            return;
        }
        overlay(
            self.emit.entry(p.clone()).or_default(),
            trigger,
            output,
            Fixed::union,
        );
    }

    pub(super) fn transfers(&self) -> impl Iterator<Item = (&P, &Fixed<L>)> {
        self.pass.iter()
    }

    pub(super) fn emissions(&self) -> impl Iterator<Item = (&P, &Fixed<L>, &Fixed<L>)> {
        self.emit.iter().flat_map(|(p, groups)| {
            groups
                .iter()
                .map(move |(output, trigger)| (p, trigger, output))
        })
    }

    pub fn union(&self, other: &Self) -> Self {
        if self.is_empty() {
            return other.clone();
        }
        let mut result = self.clone();
        result.constant = result.constant.union(&other.constant);
        for (p, range) in &other.pass {
            add_range(&mut result.pass, p.clone(), range.clone());
        }
        for (p, trigger, output) in other.emissions() {
            result.add_emit(p, trigger.clone(), output.clone());
        }
        result
    }

    fn filter(&self, filter: impl Fn(&Fixed<L>) -> Fixed<L>) -> Self {
        let mut result = Self::fixed(filter(&self.constant));
        for (p, range) in &self.pass {
            add_range(&mut result.pass, p.clone(), filter(range));
        }
        for (p, trigger, output) in self.emissions() {
            result.add_emit(p, trigger.clone(), filter(output));
        }
        result
    }

    pub fn minus(&self, mask: &Fixed<L>) -> Self {
        self.filter(|range| range.minus(mask))
    }

    pub fn intersect(&self, mask: &Fixed<L>) -> Self {
        self.filter(|range| range.intersect(mask))
    }

    pub fn hits(&self, mask: &Fixed<L>) -> Condition<L, P> {
        let mut condition = Condition {
            unconditional: !self.constant.intersect(mask).is_empty(),
            ..Condition::default()
        };
        for (p, range) in &self.pass {
            add_range(&mut condition.hits, p.clone(), range.intersect(mask));
        }
        for (p, trigger, output) in self.emissions() {
            if !output.intersect(mask).is_empty() {
                add_range(&mut condition.hits, p.clone(), trigger.clone());
            }
        }
        condition
    }

    pub fn emit(&self, trigger: &Fixed<L>, output: &Fixed<L>) -> Self {
        self.hits(trigger).emit(output)
    }

    pub fn substitute(&self, args: &BTreeMap<P, Self>) -> Self {
        let mut result = Self::fixed(self.constant.clone());
        for (p, range) in &self.pass {
            if let Some(row) = args.get(p) {
                result = result.union(&row.intersect(range));
            } else {
                add_range(&mut result.pass, p.clone(), range.clone());
            }
        }
        for (p, trigger, output) in self.emissions() {
            if let Some(row) = args.get(p) {
                result = result.union(&row.emit(trigger, output));
            } else {
                result.add_emit(p, trigger.clone(), output.clone());
            }
        }
        result
    }

    pub fn max(&self) -> Fixed<L> {
        self.pass
            .values()
            .chain(self.emit.values().flat_map(BTreeMap::keys))
            .fold(self.constant.clone(), |out, next| out.union(next))
    }

    /// Canonicalize the observations at zero and singleton inputs. Never
    /// discard an input source during a recursive iteration.
    pub fn stable(&self) -> Self {
        if self.emit.is_empty() && self.constant.is_empty() {
            return self.clone();
        }
        let mut result = Self::fixed(self.constant.clone());
        for (p, range) in &self.pass {
            add_range(&mut result.pass, p.clone(), range.minus(&self.constant));
        }
        for (p, trigger, output) in self.emissions() {
            let output = output.minus(&self.constant);
            if output.is_empty() {
                continue;
            }
            let diagonal = output.intersect(trigger);
            if let Some(range) = result.pass.get_mut(p) {
                *range = range.minus(&diagonal);
                if range.is_empty() {
                    result.pass.remove(p);
                }
            }
            let mut rest = trigger.clone();
            for point in diagonal.singletons() {
                add_range(&mut result.pass, p.clone(), point.clone());
                result.add_emit(p, point.clone(), output.minus(&point));
                rest = rest.minus(&point);
            }
            result.add_emit(p, rest, output);
        }
        result
    }

    pub fn gate(&self, outer: &Condition<L, P>, mode: Mode) -> Self {
        if outer.is_never() {
            return Self::empty();
        }
        match mode {
            Mode::Recursive => {
                // The same disjoint-source argument as Condition::gate lets us
                // keep every nonconstant fact and pair only the constant ones.
                let mut result = self.clone();
                result.constant = Fixed::empty();
                result.union(&outer.emit(&self.constant))
            }
            Mode::Stable => {
                let inner = self.stable();
                if outer.is_always() {
                    return inner;
                }
                let mut groups = BTreeMap::new();
                for (p, trigger, output) in inner.emissions() {
                    let condition = Condition {
                        unconditional: false,
                        hits: BTreeMap::from([(p.clone(), trigger.clone())]),
                    };
                    overlay(&mut groups, output.clone(), condition, Condition::or);
                }
                let mut result = outer.stable().emit(&inner.constant);
                result.pass = inner.pass;
                for (condition, output) in groups {
                    result = result.union(&condition.gate(outer, mode).emit(&output));
                }
                result.stable()
            }
        }
    }

    /// Labels that can escape this row without being allowed by rhs.
    /// Compare zero and each symbolic singleton. A pass on the right can
    /// cover a fixed output only when all tested inputs are that very point.
    pub fn violations(&self, rhs: &Self) -> Fixed<L> {
        let mut bad = self.constant.minus(&rhs.constant);
        for (p, range) in &self.pass {
            let mut missing = range.minus(&rhs.constant);
            if let Some(pass) = rhs.pass.get(p) {
                missing = missing.minus(pass);
            }
            if let Some(groups) = rhs.emit.get(p) {
                for (output, trigger) in groups {
                    missing = missing.minus(&trigger.intersect(output));
                }
            }
            bad = bad.union(&missing);
        }
        for (p, trigger, output) in self.emissions() {
            let need = output.minus(&rhs.constant);
            let mut remaining = trigger.clone();
            let mut check = |domain: &Fixed<L>, mut uncovered: Fixed<L>| {
                if domain.is_empty() {
                    return;
                }
                if domain.is_singleton() && rhs.pass.get(p).is_some_and(|r| domain.is_subset(r)) {
                    uncovered = uncovered.minus(domain);
                }
                bad = bad.union(&uncovered);
            };
            if let Some(groups) = rhs.emit.get(p) {
                for (provided, domain) in groups {
                    check(&trigger.intersect(domain), need.minus(provided));
                    remaining = remaining.minus(domain);
                }
            }
            check(&remaining, need);
        }
        bad
    }

    pub fn is_subset(&self, rhs: &Self) -> bool {
        self.violations(rhs).is_empty()
    }

    /// For each output the two requirements are disjunctions of hits.
    /// Their conjunction is representable exactly if one implies the other.
    /// Different outputs may choose different directions.
    pub fn meet(&self, rhs: &Self) -> Option<Self> {
        let restrict = self.violations(rhs);
        if restrict.is_empty() {
            return Some(self.stable());
        }
        if !restrict.intersect(&rhs.violations(self)).is_empty() {
            return None;
        }
        Some(
            self.minus(&restrict)
                .union(&rhs.intersect(&restrict))
                .stable(),
        )
    }
}

#[cfg(test)]
mod tests;
