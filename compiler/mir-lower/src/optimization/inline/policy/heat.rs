//! Frequency belongs to a logical location, not its target.

use super::{cold_blocks, graph, mir};
use crate::optimization::allocation::ControlFlow;
use mir::optimization_report::{InlineHeat, InlineHeatSource, ProfileHeat};
use scoop_profile::{Count, HeatClass, MissingCount};

pub(in crate::optimization) fn heats(body: &mir::Body) -> Vec<InlineHeat> {
    let cyclic = graph::cyclic_nodes(&graph::block_edges(body));
    let nesting = if cyclic.iter().any(|&cycle| cycle) {
        ControlFlow::new(body).loop_nesting()
    } else {
        vec![Default::default(); body.blocks.len()]
    };
    let cold = cold_blocks(&body.blocks.iter().collect::<Vec<_>>());
    body.blocks
        .iter()
        .map(|(id, _)| {
            let loop_nesting = nesting[graph::index(id)];
            let depth = loop_nesting
                .depth
                .max(usize::from(cyclic[graph::index(id)]));
            let (source, numerator, denominator) = if cold.contains(&id) {
                (InlineHeatSource::ColdExit, 1, 8)
            } else if depth != 0 {
                (InlineHeatSource::Loop, [1, 4, 16, 32][depth.min(3)], 1)
            } else {
                (InlineHeatSource::Ordinary, 1, 1)
            };
            InlineHeat {
                source,
                loop_depth: depth,
                loop_header: loop_nesting.header,
                numerator,
                denominator,
                profile: None,
                sample: None,
            }
        })
        .collect()
}

pub(in crate::optimization) fn with_profile(
    mut heat: InlineHeat,
    marker: Option<&mir::ProfileMarker>,
    profiling: &mir::MirProfiling,
) -> InlineHeat {
    let Some(feedback) = &profiling.feedback else {
        return heat;
    };
    if feedback.samples.is_some() {
        return heat;
    }
    let (count, frequency) = marker
        .map(|marker| feedback.scoped_activity(&marker.resolve(profiling)))
        .unwrap_or((
            Count::Missing(MissingCount::NotEmitted),
            Err(MissingCount::NotEmitted),
        ));
    let global = match count {
        Count::Observed {
            value,
            partial: false,
        } if frequency.is_ok_and(|f| !f.partial) || frequency == Err(MissingCount::ZeroEntry) => {
            feedback.program.classify(value)
        }
        _ => None,
    };
    heat.profile = Some(ProfileHeat {
        location: marker.map(|marker| profiling.location(marker.site)),
        count,
        global,
        frequency,
    });
    if let Ok(frequency) = frequency {
        let (calls, entries) = (frequency.calls as u128, frequency.entries as u128);
        let (numerator, denominator) = if calls * 8 < entries {
            (1, 8)
        } else if calls > entries * 32 {
            (32, 1)
        } else {
            (frequency.calls, frequency.entries)
        };
        heat.source = InlineHeatSource::Profile;
        heat.numerator = numerator;
        heat.denominator = denominator;
    }
    heat
}

pub(in crate::optimization::inline) fn for_inline(
    baseline: InlineHeat,
    marker: Option<&mir::ProfileMarker>,
    profiling: &mir::MirProfiling,
) -> InlineHeat {
    if let Some(samples) = profiling.feedback.as_ref().and_then(|f| f.samples.as_ref()) {
        let Some(site) = marker.map(|m| m.resolve(profiling)) else {
            return baseline;
        };
        let Some(&weight) = samples.weights.get(&site).filter(|w| w.0 != 0) else {
            return baseline;
        };
        let mut heat = baseline;
        heat.sample = Some((site.location, weight));
        heat.source = InlineHeatSource::Sample;
        // Use the same bounded range as exact feedback. A hot call inside a loop
        // can then outrank the ordinary single-loop multiplier.
        let relative = u128::from(weight.0) * 32 / u128::from(samples.hottest_site().0);
        if relative >= 4 {
            if u128::from(heat.numerator) < relative * u128::from(heat.denominator) {
                (heat.numerator, heat.denominator) = (relative as u64, 1);
            }
        } else {
            (heat.numerator, heat.denominator) = (1, 8);
        }
        return heat;
    }
    let mut heat = with_profile(baseline, marker, profiling);
    let score = match heat.profile.and_then(|p| p.global) {
        Some(HeatClass::Cold) => (1, 8),
        Some(HeatClass::Hot) if u128::from(heat.numerator) < 4 * u128::from(heat.denominator) => {
            (4, 1)
        }
        _ => return heat,
    };
    heat.source = InlineHeatSource::Profile;
    (heat.numerator, heat.denominator) = score;
    heat
}

pub(in crate::optimization) fn compare(left: InlineHeat, right: InlineHeat) -> std::cmp::Ordering {
    let by_sample = left
        .sample
        .map(|(_, w)| w)
        .unwrap_or_default()
        .cmp(&right.sample.map(|(_, w)| w).unwrap_or_default());
    if !by_sample.is_eq() {
        return by_sample;
    }
    let priority = |heat: InlineHeat| match heat.profile {
        Some(ProfileHeat {
            global: Some(class),
            count: Count::Observed { value, .. },
            ..
        }) => (class, value),
        _ => (HeatClass::Normal, 0),
    };
    let ratio = |heat: InlineHeat| {
        heat.profile
            .and_then(|p| p.global.and(p.frequency.ok()))
            .map_or((heat.numerator, heat.denominator), |f| (f.calls, f.entries))
    };
    priority(left).cmp(&priority(right)).then_with(|| {
        let (ln, ld) = ratio(left);
        let (rn, rd) = ratio(right);
        (u128::from(ln) * u128::from(rd)).cmp(&(u128::from(rn) * u128::from(ld)))
    })
}
