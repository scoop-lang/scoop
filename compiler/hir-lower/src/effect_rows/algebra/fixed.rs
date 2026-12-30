//! A concrete mask toggles membership at selected nodes of a forest.
//! The roots are markers, bindings, and the Throwable family. Exact dynamic
//! types are leaves, including an exact instance of an open class.
//! A type application that may still coincide with another label is a
//! symbolic membership test with a concrete mask on each branch.

use std::collections::BTreeSet;
use std::convert::Infallible;

use scoop_hir::effect_rows::{self as hir, Region};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fixed<L>(Mask<L>);

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Mask<L> {
    Ground(BTreeSet<Region<L>>),
    Test {
        label: Region<L>,
        yes: Box<Fixed<L>>,
        no: Box<Fixed<L>>,
    },
}

impl<L> Default for Fixed<L> {
    fn default() -> Self {
        Self(Mask::Ground(BTreeSet::new()))
    }
}

fn covers<L: Eq>(outer: &Region<L>, inner: &Region<L>) -> bool {
    match (outer, inner) {
        (Region::Markers, Region::Marker(_)) | (Region::Bindings, Region::Binding(_)) => true,
        (Region::Family(parent), Region::Family(child) | Region::Exact(child)) => {
            child.starts_with(parent)
        }
        _ => outer == inner,
    }
}

// Two regions are either nested or disjoint. A boundary contributes by
// parity, so the intersection distributes over pairs of boundaries.
fn intersection<L: Clone + Ord>(
    left: &BTreeSet<Region<L>>,
    right: &BTreeSet<Region<L>>,
) -> BTreeSet<Region<L>> {
    let mut result = BTreeSet::new();
    for a in left {
        for b in right {
            let region = if covers(a, b) {
                b
            } else if covers(b, a) {
                a
            } else {
                continue;
            };
            if !result.remove(region) {
                result.insert(region.clone());
            }
        }
    }
    result
}

#[derive(Clone, Copy)]
enum Operation {
    Union,
    Intersection,
    Difference,
}

impl<L: Clone + Ord> Fixed<L> {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn ground(region: Region<L>) -> Self {
        Self(Mask::Ground(BTreeSet::from([region])))
    }

    pub fn all() -> Self {
        Self(Mask::Ground(BTreeSet::from([
            Region::Markers,
            Region::Bindings,
            Region::Family(Vec::new()),
        ])))
    }

    pub fn bindings() -> Self {
        Self::ground(Region::Bindings)
    }

    /// Executable roots may carry ordinary marker atoms. Keep an open marker
    /// domain intact, since a finite exclusion list cannot rule out a required
    /// declaration from a dependency that has not been seen here.
    pub fn requirements(&self, required: impl Fn(&L) -> bool) -> Self {
        fn visit<L: Clone + Ord>(set: &Fixed<L>, required: &impl Fn(&L) -> bool) -> Fixed<L> {
            match &set.0 {
                Mask::Ground(nodes) => {
                    let open = nodes.contains(&Region::Markers);
                    Fixed(Mask::Ground(
                        nodes
                            .iter()
                            .filter(|r| match r {
                                Region::Markers | Region::Bindings | Region::Binding(_) => true,
                                Region::Marker(key) => open || required(key),
                                Region::Family(_) | Region::Exact(_) => false,
                            })
                            .cloned()
                            .collect(),
                    ))
                }
                Mask::Test { label, yes, no } => {
                    // Requiredness belongs to the declaration. An ordinary
                    // marker cannot coincide with any required atom after
                    // substitution, so only its negative branch is relevant.
                    if matches!(label, Region::Marker(key) if !required(key)) {
                        return visit(no, required);
                    }
                    Fixed::branch(label.clone(), visit(yes, required), visit(no, required))
                }
            }
        }
        visit(self, &required)
    }

    pub fn exceptions() -> Self {
        Self::family(Vec::new())
    }

    pub fn binding(key: L) -> Self {
        Self::ground(Region::Binding(key))
    }

    pub fn marker(key: L) -> Self {
        Self::ground(Region::Marker(key))
    }

    pub fn family(path: Vec<L>) -> Self {
        Self::ground(Region::Family(path))
    }

    pub fn exact(path: Vec<L>) -> Self {
        Self::ground(Region::Exact(path))
    }

    fn branch(label: Region<L>, yes: Self, no: Self) -> Self {
        if yes == no {
            yes
        } else {
            Self(Mask::Test {
                label,
                yes: Box::new(yes),
                no: Box::new(no),
            })
        }
    }

    pub fn symbolic_marker(label: L) -> Self {
        Self::branch(
            Region::Marker(label),
            Self::ground(Region::Markers),
            Self::empty(),
        )
    }

    pub fn symbolic_binding(label: L) -> Self {
        Self::branch(Region::Binding(label), Self::bindings(), Self::empty())
    }

    pub fn symbolic_family(path: Vec<L>) -> Self {
        Self::branch(Region::Family(path), Self::exceptions(), Self::empty())
    }

    pub fn symbolic_exact(path: Vec<L>) -> Self {
        Self::symbolic_family(path.clone()).intersect(&Self::branch(
            Region::Exact(path),
            Self::exceptions(),
            Self::empty(),
        ))
    }

    pub fn is_empty(&self) -> bool {
        matches!(&self.0, Mask::Ground(nodes) if nodes.is_empty())
    }

    pub fn is_subset(&self, rhs: &Self) -> bool {
        self == rhs || self.minus(rhs).is_empty()
    }

    pub(in crate::effect_rows) fn is_symbolic(&self) -> bool {
        matches!(self.0, Mask::Test { .. })
    }

    pub(super) fn is_singleton(&self) -> bool {
        matches!(&self.0, Mask::Ground(nodes)
            if nodes.len() == 1 && nodes.first().is_some_and(is_leaf))
    }

    /// Singleton regions identified by a concrete, positive leaf boundary.
    pub(super) fn singletons(&self) -> Vec<Self> {
        let Mask::Ground(nodes) = &self.0 else {
            return Vec::new();
        };
        nodes
            .iter()
            .filter(|region| is_leaf(region))
            .filter(|region| nodes.iter().filter(|outer| covers(outer, region)).count() % 2 == 1)
            .cloned()
            .map(Self::ground)
            .collect()
    }

    pub fn union(&self, rhs: &Self) -> Self {
        self.combine(rhs, Operation::Union)
    }

    pub fn intersect(&self, rhs: &Self) -> Self {
        self.combine(rhs, Operation::Intersection)
    }

    pub fn minus(&self, rhs: &Self) -> Self {
        self.combine(rhs, Operation::Difference)
    }

    fn combine(&self, rhs: &Self, op: Operation) -> Self {
        if self == rhs {
            return match op {
                Operation::Union | Operation::Intersection => self.clone(),
                Operation::Difference => Self::empty(),
            };
        }
        if self.is_empty() || rhs.is_empty() {
            return match op {
                Operation::Union if self.is_empty() => rhs.clone(),
                Operation::Union | Operation::Difference => self.clone(),
                Operation::Intersection => Self::empty(),
            };
        }
        use Mask::*;
        match (&self.0, &rhs.0) {
            (Ground(a), Ground(b)) => {
                let both = intersection(a, b);
                // A ∪ B = A xor B xor (A ∩ B); A - B = A xor (A ∩ B).
                Self(Ground(match op {
                    Operation::Union => &(a ^ b) ^ &both,
                    Operation::Intersection => both,
                    Operation::Difference => a ^ &both,
                }))
            }
            (
                Test {
                    label: a,
                    yes: x,
                    no: y,
                },
                Test {
                    label: b,
                    yes: u,
                    no: v,
                },
            ) if a == b => Self::branch(a.clone(), x.combine(u, op), y.combine(v, op)),
            (Test { label, yes, no }, other) if !matches!(other, Test { label: b, .. } if b < label) => {
                Self::branch(label.clone(), yes.combine(rhs, op), no.combine(rhs, op))
            }
            (_, Test { label, yes, no }) => {
                Self::branch(label.clone(), self.combine(yes, op), self.combine(no, op))
            }
            (Test { label, yes, no }, Ground(_)) => {
                Self::branch(label.clone(), yes.combine(rhs, op), no.combine(rhs, op))
            }
        }
    }

    /// Only the symbolic tests can mention uninstantiated ordinary types.
    /// A replacement may change the ancestor path of a throw or identify two
    /// previously distinct applications. Rebuild the tests by set operations
    /// to restore their order and remove contradictory branches.
    pub fn resolve(&self, mut apply: impl FnMut(&Region<L>) -> Self) -> Self {
        self.resolve_inner(&mut apply)
    }

    fn resolve_inner(&self, apply: &mut impl FnMut(&Region<L>) -> Self) -> Self {
        let Mask::Test { label, yes, no } = &self.0 else {
            return self.clone();
        };
        let test = apply(label);
        let yes = yes.resolve_inner(apply);
        let no = no.resolve_inner(apply);
        yes.intersect(&test).union(&no.minus(&test))
    }

    pub fn describe(&self, label: impl Fn(&L) -> String) -> String {
        self.format_mask(&label)
    }

    fn format_mask(&self, label: &impl Fn(&L) -> String) -> String {
        let name = |region: &Region<L>| match region {
            Region::Markers => "all markers".to_owned(),
            Region::Bindings => "all required bindings".to_owned(),
            Region::Marker(id) | Region::Binding(id) => label(id),
            Region::Family(path) | Region::Exact(path) => {
                let ty = path
                    .last()
                    .map(label)
                    .unwrap_or_else(|| "Throwable".to_owned());
                format!("Throw<{ty}>")
            }
        };
        match &self.0 {
            Mask::Test {
                label: test,
                yes,
                no,
            } => {
                let atom = name(test);
                if no.is_empty()
                    && let Mask::Ground(roots) = &yes.0
                    && roots.len() == 1
                    && roots.iter().any(|root| covers(root, test))
                {
                    format!("{{{atom}}}")
                } else if no.is_empty() {
                    format!("({atom} ∩ {})", yes.format_mask(label))
                } else {
                    format!(
                        "(({atom} ∩ {}) ∪ ({} - {atom}))",
                        yes.format_mask(label),
                        no.format_mask(label)
                    )
                }
            }
            Mask::Ground(_) if self == &Self::all() => "Ω".to_owned(),
            Mask::Ground(nodes) => {
                let mut regions = Vec::new();
                for region in nodes {
                    let count = nodes.iter().filter(|parent| covers(parent, region)).count();
                    if count > 1 {
                        let target = name(region);
                        regions.push(format!(
                            "{} {target}",
                            if count % 2 == 0 { "-" } else { "+" }
                        ));
                    } else {
                        regions.push(name(region));
                    }
                }
                format!("{{{}}}", regions.join(", "))
            }
        }
    }

    pub(super) fn to_hir(&self) -> hir::Fixed<L> {
        let mut cases = Vec::new();
        self.collect_cases(&mut Vec::new(), &mut cases);
        hir::Fixed { cases }
    }

    fn collect_cases(&self, tests: &mut Vec<(Region<L>, bool)>, cases: &mut Vec<hir::Case<L>>) {
        match &self.0 {
            Mask::Ground(nodes) => {
                if !nodes.is_empty() {
                    cases.push(hir::Case {
                        tests: tests.clone(),
                        boundaries: nodes.iter().cloned().collect(),
                    });
                }
            }
            Mask::Test { label, yes, no } => {
                tests.push((label.clone(), true));
                yes.collect_cases(tests, cases);
                tests.pop();
                tests.push((label.clone(), false));
                no.collect_cases(tests, cases);
                tests.pop();
            }
        }
    }

    pub(super) fn from_hir(source: hir::Fixed<L>) -> Self {
        source.cases.into_iter().fold(Self::empty(), |all, case| {
            let mut part = Self(Mask::Ground(case.boundaries.into_iter().collect()));
            for (label, positive) in case.tests {
                let filter = Self::branch(label, Self::all(), Self::empty());
                part = if positive {
                    part.intersect(&filter)
                } else {
                    part.minus(&filter)
                };
            }
            all.union(&part)
        })
    }

    pub fn try_export<M, E>(
        &self,
        label: impl FnMut(&L) -> Result<M, E>,
    ) -> Result<hir::Fixed<M>, E> {
        self.to_hir().try_map(label)
    }

    pub fn export<M>(&self, mut label: impl FnMut(&L) -> M) -> hir::Fixed<M> {
        let Ok(result) = self.try_export(|l| Ok::<_, Infallible>(label(l)));
        result
    }

    pub fn try_import<M, E>(
        source: &hir::Fixed<M>,
        label: impl FnMut(&M) -> Result<L, E>,
    ) -> Result<Self, E> {
        source.try_map(label).map(Self::from_hir)
    }

    pub fn import<M>(source: &hir::Fixed<M>, mut label: impl FnMut(&M) -> L) -> Self {
        let Ok(result) = Self::try_import(source, |l| Ok::<_, Infallible>(label(l)));
        result
    }
}

fn is_leaf<L>(region: &Region<L>) -> bool {
    matches!(
        region,
        Region::Marker(_) | Region::Binding(_) | Region::Exact(_)
    )
}
