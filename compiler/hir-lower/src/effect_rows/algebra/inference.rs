use std::collections::BTreeSet;

use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InferenceError<L, P> {
    Conflict {
        input: usize,
        labels: Fixed<L>,
    },
    Ambiguous {
        input: usize,
        labels: Fixed<L>,
        candidates: Vec<P>,
    },
    Missing(P),
    Postcheck {
        input: usize,
        labels: Fixed<L>,
    },
    Unproven {
        input: usize,
    },
}

type Input<L, P> = (Row<L, P>, Row<L, P>);
type Solution<L, P> = (BTreeMap<P, Row<L, P>>, Option<InferenceError<L, P>>);

/// Only masks fixed before this call may participate in inverse inference.
/// Caller rows are already bound, including on recursive calls to the same
/// declaration. Return all lower bounds even if a later check fails.
pub fn infer<L: Clone + Ord, P: Clone + Ord>(
    bounds: &BTreeMap<P, Fixed<L>>,
    inputs: &[Input<L, P>],
) -> Solution<L, P> {
    let mut args: BTreeMap<_, _> = bounds.keys().map(|p| (p.clone(), Row::empty())).collect();
    let mut sourced = BTreeSet::new();
    let mut positive = Vec::new();
    let mut error = None;
    for (input, (actual, formal)) in inputs.iter().enumerate() {
        if !formal.emit.is_empty() || formal.pass.keys().any(|p| !bounds.contains_key(p)) {
            continue;
        }
        let need = actual.minus(&formal.constant);
        let mut available = Fixed::empty();
        let mut overlap = Fixed::empty();
        let mut ranges = Vec::new();
        for (p, mask) in &formal.pass {
            sourced.insert(p);
            let range = bounds[p].intersect(mask);
            overlap = overlap.union(&available.intersect(&range));
            available = available.union(&range);
            ranges.push((p, range));
        }
        let bad = need.minus(&available);
        if !bad.is_empty() && error.is_none() {
            let labels = bad.max();
            error = Some(if labels.is_symbolic() {
                InferenceError::Unproven { input }
            } else {
                InferenceError::Conflict { input, labels }
            });
        }
        for (p, range) in &ranges {
            let must = need.intersect(&range.minus(&overlap));
            let lower = args.entry((*p).clone()).or_default();
            *lower = lower.union(&must);
        }
        positive.push((input, ranges));
    }
    if error.is_none()
        && let Some(p) = bounds.keys().find(|p| !sourced.contains(p))
    {
        error = Some(InferenceError::Missing(p.clone()));
    }
    if error.is_none() {
        for (input, ranges) in &positive {
            let (actual, formal) = &inputs[*input];
            let labels = actual.violations(&formal.substitute(&args));
            if !labels.is_empty() {
                error = Some(
                    if labels.is_symbolic() || ranges.iter().any(|(_, r)| r.is_symbolic()) {
                        InferenceError::Unproven { input: *input }
                    } else {
                        let candidates = ranges
                            .iter()
                            .filter(|(_, range)| !range.intersect(&labels).is_empty())
                            .map(|(p, _)| (*p).clone())
                            .collect();
                        InferenceError::Ambiguous {
                            input: *input,
                            labels,
                            candidates,
                        }
                    },
                );
                break;
            }
        }
    }
    if error.is_none() {
        for (input, (actual, formal)) in inputs.iter().enumerate() {
            if positive.binary_search_by_key(&input, |(i, _)| *i).is_ok() {
                continue;
            }
            let labels = actual.violations(&formal.substitute(&args));
            if !labels.is_empty() {
                error = Some(if labels.is_symbolic() {
                    InferenceError::Unproven { input }
                } else {
                    InferenceError::Postcheck { input, labels }
                });
                break;
            }
        }
    }
    (args, error)
}
