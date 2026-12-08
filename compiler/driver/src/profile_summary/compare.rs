//! Distribution overlap over measured, versioned source events and inline contexts.
use std::collections::{BTreeMap, BTreeSet};

use scoop_profile::{
    BodyId, BodyKey, Count, Counter, Fingerprint, InlineOrigin, Location, PositionKind,
    ProfileConeId, ReceiverLocation,
};
use scoopc::profiling::LoadedProfile;
use serde_json::{Value, json};

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
struct Site {
    point: Counter,
    cone: Option<ProfileConeId>,
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Outcome {
    Entry,
    Then,
    Else,
    Default,
    Case(u64),
    Receiver(u64),
    Callable(BodyId),
    CopySize(u64),
    OtherSizes,
}

impl Outcome {
    fn json(self) -> Value {
        match self {
            Self::Entry => json!("entry"),
            Self::Then => json!("then"),
            Self::Else => json!("else"),
            Self::Default => json!("default"),
            Self::Case(bits) => json!({"case":bits}),
            Self::CopySize(bytes) => json!({"bytes": bytes}),
            Self::OtherSizes => json!("other-sizes"),
            Self::Callable(body) => json!({"body": body}),
            Self::Receiver(ty) => json!({"type": ty}),
        }
    }
}

type Bins = BTreeMap<Outcome, Count>;

#[derive(Default)]
struct Group {
    sites: BTreeMap<Site, Bins>,
    unmapped: u128,
}

#[derive(Default)]
struct Distribution<'a> {
    names: BTreeMap<BodyKey, &'a str>,
    versions: BTreeMap<BodyId, BTreeSet<Fingerprint>>,
    entries: Group,
    branches: Group,
    receivers: Group,
    callables: Group,
    copies: Group,
}

impl<'a> Distribution<'a> {
    fn new(profile: &'a LoadedProfile) -> Self {
        let mut result = Self::default();
        let mut scopes = BTreeMap::<_, BTreeSet<Vec<InlineOrigin>>>::new();
        for record in profile.maps.iter().flat_map(|map| &map.records) {
            for counter in &record.counters {
                scopes
                    .entry(counter.location.body)
                    .or_default()
                    .insert(counter.inlined_at.clone());
            }
        }
        for layout in profile.maps.iter().flat_map(|map| &map.bodies) {
            if result.names.insert(layout.key, &layout.name).is_some() {
                continue;
            }
            result
                .versions
                .entry(layout.key.body)
                .or_default()
                .insert(layout.key.fingerprint);
            let mut paths = scopes.remove(&layout.key).unwrap_or_default();
            paths.insert(Vec::new());
            for path in paths {
                let mut switch_default = None;
                for (index, position) in layout.positions.iter().enumerate() {
                    let (group, outcome, first) = match position.kind {
                        PositionKind::Entry => (&mut result.entries, Outcome::Entry, index),
                        PositionKind::ThenEdge => (&mut result.branches, Outcome::Then, index),
                        PositionKind::ElseEdge => {
                            // The MIR layout assigns true then false consecutively for each branch.
                            let first = index
                                .checked_sub(1)
                                .filter(|&prev| {
                                    layout.positions[prev].kind == PositionKind::ThenEdge
                                })
                                .unwrap_or(index);
                            (&mut result.branches, Outcome::Else, first)
                        }
                        PositionKind::SwitchDefault => {
                            switch_default = Some(index);
                            (&mut result.branches, Outcome::Default, index)
                        }
                        PositionKind::SwitchCase(bits) => (
                            &mut result.branches,
                            Outcome::Case(bits),
                            switch_default.unwrap_or(index),
                        ),
                        _ => continue,
                    };
                    let mut point = Counter {
                        location: Location {
                            body: layout.key,
                            position: index as u32,
                        },
                        inlined_at: path.clone(),
                    };
                    let count = profile.feedback.scoped_count(&point);
                    point.location.position = first as u32;
                    group
                        .sites
                        .entry(Site { point, cone: None })
                        .or_default()
                        .insert(outcome, count);
                }
            }
        }
        for map in profile.maps.iter().filter_map(|map| map.receivers.as_ref()) {
            for probe in &map.sites {
                let Some(point) = &probe.call else { continue };
                let site = Site {
                    point: point.clone(),
                    cone: Some(map.cone),
                };
                let location = ReceiverLocation {
                    cone: map.cone,
                    call: point.clone(),
                };
                if probe.callable_signature.is_some() {
                    let bins = result.callables.sites.entry(site).or_default();
                    if let Some(counts) = profile.feedback.callable_targets.get(&location) {
                        bins.extend(counts.bodies.iter().map(|(&body, &value)| {
                            (
                                Outcome::Callable(body),
                                Count::Observed {
                                    value,
                                    partial: false,
                                },
                            )
                        }));
                    }
                    continue;
                }
                let bins = result.receivers.sites.entry(site).or_default();
                if let Some(types) = profile.feedback.receiver_types(&location) {
                    for (&ty, &value) in types {
                        bins.insert(
                            Outcome::Receiver(ty),
                            Count::Observed {
                                value,
                                partial: false,
                            },
                        );
                    }
                }
            }
        }
        for (point, lengths) in &profile.feedback.copy_lengths {
            let site = Site {
                point: point.clone(),
                cone: None,
            };
            let bins = result.copies.sites.entry(site).or_default();
            for (&size, &value) in &lengths.sizes {
                bins.insert(
                    Outcome::CopySize(size),
                    Count::Observed {
                        value,
                        partial: lengths.partial,
                    },
                );
            }
            // A pooled range or trimmed tail has no comparable exact length.
            bins.insert(
                Outcome::OtherSizes,
                Count::Observed {
                    value: lengths.other,
                    partial: lengths.partial || lengths.other != 0,
                },
            );
        }
        if let Some(coverage) = &profile.feedback.receiver_coverage {
            result.callables.unmapped = coverage.unmapped_callable_observations;
            result.receivers.unmapped = u128::from(coverage.missing_observations)
                + u128::from(coverage.ambiguous_observations);
        }
        result
    }

    fn changed(&self, site: &Site) -> bool {
        let changed = |body: BodyKey| {
            self.versions
                .get(&body.body)
                .is_some_and(|versions| !versions.contains(&body.fingerprint))
        };
        changed(site.point.location.body)
            || site
                .point
                .inlined_at
                .iter()
                .any(|frame| matches!(frame, InlineOrigin::Call(pos) if changed(pos.body)))
    }
}

fn amount(count: Option<&Count>) -> u64 {
    match count {
        Some(Count::Observed { value, .. }) => *value,
        _ => 0,
    }
}

fn complete(count: Option<&Count>) -> bool {
    matches!(count, Some(Count::Observed { partial: false, .. }))
}

fn mass(bins: &Bins) -> u128 {
    bins.values()
        .map(|count| u128::from(amount(Some(count))))
        .sum()
}

#[derive(Default)]
struct Coverage {
    total: u128,
    zero: usize,
    missing: usize,
    partial: usize,
    exclusive: u128,
    changed: u128,
    uncertain: u128,
}

impl Coverage {
    fn new(group: &Group) -> Self {
        let mut result = Self {
            total: group.unmapped,
            uncertain: group.unmapped,
            ..Self::default()
        };
        for bins in group.sites.values() {
            result.missing += usize::from(bins.is_empty());
            for row in bins.values() {
                result.total += u128::from(amount(Some(row)));
                match row {
                    Count::Missing(_) => result.missing += 1,
                    Count::Observed { partial: true, .. } => result.partial += 1,
                    Count::Observed {
                        value: 0,
                        partial: false,
                    } => result.zero += 1,
                    _ => {}
                }
            }
        }
        result
    }

    fn fraction(&self, part: u128) -> f64 {
        if self.total == 0 {
            0.
        } else {
            part as f64 / self.total as f64
        }
    }

    fn json(&self) -> Value {
        json!({
            "observed_count": self.total.to_string(),
            "measured_zero": self.zero,
            "missing": self.missing,
            "partial": self.partial,
            "only_share": self.fraction(self.exclusive),
            "changed_body_share": self.fraction(self.changed),
            "uncertain_share": self.fraction(self.uncertain),
        })
    }

    fn unmatched(&mut self, count: Option<&Count>, other_missing: bool, changed: bool) {
        let value = u128::from(amount(count));
        if !complete(count) || other_missing {
            self.uncertain += value;
        } else if changed {
            self.changed += value;
        } else {
            self.exclusive += value;
        }
    }
}

struct Change<'a> {
    site: &'a Site,
    outcome: Outcome,
    baseline_share: f64,
    candidate_share: f64,
}

impl Change<'_> {
    fn difference(&self) -> f64 {
        self.candidate_share - self.baseline_share
    }
}

fn compare(
    baseline: &Group,
    candidate: &Group,
    layouts: [&Distribution<'_>; 2],
    include_sites: bool,
) -> Value {
    let mut baseline_coverage = Coverage::new(baseline);
    let mut candidate_coverage = Coverage::new(candidate);
    let mut overlap = 0.0_f64;
    let mut changes = Vec::new();
    let mut sites = Vec::new();
    let empty = Bins::new();
    let site_label = |site: &Site| {
        let name = layouts
            .iter()
            .find_map(|layout| layout.names.get(&site.point.location.body));
        json!({"name": name, "location": site.point, "cone": site.cone})
    };
    for site in baseline
        .sites
        .keys()
        .chain(candidate.sites.keys())
        .collect::<BTreeSet<_>>()
    {
        let left_site = baseline.sites.get(site);
        let right_site = candidate.sites.get(site);
        let left_bins = left_site.unwrap_or(&empty);
        let right_bins = right_site.unwrap_or(&empty);
        let left_mass = mass(left_bins);
        let right_mass = mass(right_bins);
        let mut site_overlap = 0.0_f64;
        for outcome in left_bins
            .keys()
            .chain(right_bins.keys())
            .collect::<BTreeSet<_>>()
        {
            let left = left_bins.get(outcome);
            let right = right_bins.get(outcome);
            let left_count = amount(left);
            let right_count = amount(right);
            let left_share = baseline_coverage.fraction(left_count.into());
            let right_share = candidate_coverage.fraction(right_count.into());
            if complete(left) && complete(right) {
                overlap += left_share.min(right_share);
                if left_mass != 0 && right_mass != 0 {
                    site_overlap += (left_count as f64 / left_mass as f64)
                        .min(right_count as f64 / right_mass as f64);
                }
            } else {
                baseline_coverage.unmatched(
                    left,
                    right.is_some() || right_site.is_some_and(Bins::is_empty),
                    layouts[1].changed(site),
                );
                candidate_coverage.unmatched(
                    right,
                    left.is_some() || left_site.is_some_and(Bins::is_empty),
                    layouts[0].changed(site),
                );
            }
            if left_share != right_share {
                changes.push(Change {
                    site,
                    outcome: *outcome,
                    baseline_share: left_share,
                    candidate_share: right_share,
                });
            }
        }
        if include_sites && (left_mass != 0 || right_mass != 0) {
            sites.push(json!({
                "site": site_label(site),
                "baseline_count": left_mass.to_string(),
                "candidate_count": right_mass.to_string(),
                "overlap": (left_mass > 0 && right_mass > 0).then_some(site_overlap.min(1.0)),
            }));
        }
    }
    changes.sort_by(|left, right| {
        right
            .difference()
            .abs()
            .total_cmp(&left.difference().abs())
            .then_with(|| left.site.cmp(right.site))
            .then_with(|| left.outcome.cmp(&right.outcome))
    });
    let top: Vec<_> = changes
        .into_iter()
        .take(10)
        .map(|change| {
            let observed = |group: &Group| {
                group
                    .sites
                    .get(change.site)
                    .and_then(|bins| bins.get(&change.outcome))
                    .map(|count| super::count(*count))
            };
            json!({
                "site": site_label(change.site),
                "outcome": change.outcome.json(),
                "baseline": observed(baseline),
                "candidate": observed(candidate),
                "baseline_share": change.baseline_share,
                "candidate_share": change.candidate_share,
                "share_change": change.difference(),
            })
        })
        .collect();
    json!({
        "overlap": (baseline_coverage.total != 0 && candidate_coverage.total != 0).then_some(overlap.min(1.0)),
        "baseline": baseline_coverage.json(),
        "candidate": candidate_coverage.json(),
        "largest_changes": top,
        "sites": sites,
    })
}

pub(super) fn report(baseline: &LoadedProfile, candidate: &LoadedProfile) -> Value {
    let target = &baseline.target;
    let baseline = Distribution::new(baseline);
    let candidate = Distribution::new(candidate);
    let layouts = [&baseline, &candidate];
    json!({
        "schema": 1,
        "kind": "profile-comparison",
        "target": target,
        "entries": compare(&baseline.entries, &candidate.entries, layouts, false),
        "branches": compare(&baseline.branches, &candidate.branches, layouts, true),
        "copy_lengths": compare(&baseline.copies, &candidate.copies, layouts, true),
        "callable_targets": compare(&baseline.callables, &candidate.callables, layouts, true),
        "receivers": compare(&baseline.receivers, &candidate.receivers, layouts, true),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use scoop_profile::MissingCount;

    fn point(fingerprint: &str) -> Site {
        let body = serde_json::from_value(json!({
            "body": "1a".repeat(32), "fingerprint": fingerprint.repeat(32)
        }))
        .unwrap();
        Site {
            point: Counter {
                location: Location { body, position: 0 },
                inlined_at: Vec::new(),
            },
            cone: None,
        }
    }

    #[test]
    fn changed_versions_missing_data_and_measured_zero_have_distinct_reports() {
        let left_site = point("23");
        let right_site = point("45");
        let mut left = Distribution::default();
        let mut right = Distribution::default();
        let observed = |value| Count::Observed {
            value,
            partial: false,
        };
        for (profile, site, count) in [(&mut left, &left_site, 5), (&mut right, &right_site, 9)] {
            let body = site.point.location.body;
            profile
                .versions
                .entry(body.body)
                .or_default()
                .insert(body.fingerprint);
            profile.entries.sites.insert(
                site.clone(),
                Bins::from([(Outcome::Entry, observed(count))]),
            );
        }
        let differing = compare(&left.entries, &right.entries, [&left, &right], false);
        assert_eq!(differing["overlap"], 0.0);
        assert_eq!(differing["baseline"]["changed_body_share"], 1.0);
        assert_eq!(differing["candidate"]["only_share"], 0.0);
        right.entries.sites.clear();
        right.entries.sites.insert(
            left_site.clone(),
            Bins::from([(Outcome::Entry, Count::Missing(MissingCount::MissingRecord))]),
        );
        let missing = compare(&left.entries, &right.entries, [&left, &right], false);
        assert!(missing["overlap"].is_null());
        assert_eq!(missing["baseline"]["uncertain_share"], 1.0);
        assert_eq!(missing["candidate"]["missing"], 1);
        right
            .entries
            .sites
            .get_mut(&left_site)
            .unwrap()
            .insert(Outcome::Entry, observed(0));
        let zero = compare(&left.entries, &right.entries, [&left, &right], false);
        assert!(zero["overlap"].is_null());
        assert_eq!(zero["candidate"]["measured_zero"], 1);
        assert_eq!(zero["candidate"]["missing"], 0);
        assert_eq!(zero["baseline"]["uncertain_share"], 0.0);
    }
}
