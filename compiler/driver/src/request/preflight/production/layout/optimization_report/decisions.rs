use scoop_mir::optimization_report::*;
use serde_json::{Value, json};

pub(super) fn inline(outcome: InlineOutcome) -> &'static str {
    match outcome {
        InlineOutcome::Inlined => "inlined",
        InlineOutcome::InlineHint => "inlined-by-hint",
        InlineOutcome::ClassFields => "inlined-with-class-fields",
        InlineOutcome::KnownClosure => "inlined-known-closure",
        InlineOutcome::ClosurePair => "inlined-callback-pair",
        InlineOutcome::Required => "required-expansion",
        InlineOutcome::Profitability => "not-profitable",
        InlineOutcome::CallerGrowth => "caller-growth",
        InlineOutcome::IndirectCall => "indirect-call",
        InlineOutcome::NoBody => "no-mir-body",
        InlineOutcome::UnsupportedBody => "unsupported-body",
        InlineOutcome::RecursiveCallee => "recursive-callee",
        InlineOutcome::ProtocolCallee => "protocol-callee",
        InlineOutcome::RecursiveExpansion => "recursive-expansion",
        InlineOutcome::Depth => "expansion-depth",
        InlineOutcome::GrowthExhausted => "growth-exhausted",
        InlineOutcome::ReleasePublication => "release-publication",
    }
}

pub(super) fn estimate(
    estimate: &InlineEstimate,
    inlined_at: &[scoop_profile::InlineOrigin],
) -> Value {
    json!({
        "original": {"execution": estimate.original_execution, "size": estimate.original_size},
        "baseline": {"execution": estimate.baseline_execution, "size": estimate.baseline_size},
        "ordinary": cost(estimate.ordinary),
        "inline_hint": estimate.inline_hint,
        "class_projection": match estimate.projection {
            InlineProjection::NotAttempted => json!({"status": "not-attempted"}),
            InlineProjection::Unproven => json!({"status": "unproven"}),
            InlineProjection::Estimated(estimate) => json!({"status": "estimated", "cost": cost(estimate)}),
        },
        "callback_pair": estimate.callback_pair.map(|p| json!({"cost": cost(p.cost), "region_growth": p.region_growth, "invokes": p.invokes})),
        "remaining_growth": estimate.remaining_growth, "in_loop": estimate.in_loop,
        "region_remaining_growth": estimate.region_remaining_growth,
        "caller_remaining_growth": estimate.caller_remaining_growth,
        "heat": heat(estimate.heat, inlined_at),
        "caller_size": estimate.caller_size, "result_used": estimate.result_used,
        "arguments": {"constant": estimate.constant_arguments, "exact_type": estimate.exact_arguments},
    })
}

pub(super) fn heat(heat: InlineHeat, inlined_at: &[scoop_profile::InlineOrigin]) -> Value {
    json!({
        "source": match heat.source {
            InlineHeatSource::Ordinary => "ordinary",
            InlineHeatSource::Loop => "loop",
            InlineHeatSource::ColdExit => "cold-exit",
            InlineHeatSource::Profile => "profile",
            InlineHeatSource::Sample => "cpu-sample",
        },
        "loop_depth": heat.loop_depth,
        "loop_header": heat.loop_header.map(|id| id.into_raw().into_u32()),
        "numerator": heat.numerator, "denominator": heat.denominator,
        "sample": heat.sample.map(|(location,weight)| json!({"location":location,"inlined_at":inlined_at,"weight":weight})),
        "profile": heat.profile.map(|profile| json!({
            "location": profile.location,
            "inlined_at": inlined_at,
            "absolute": count(profile.count),
            "global_heat": profile.global,
            "frequency": match profile.frequency {
                Ok(value) => json!({"calls": value.calls, "entries": value.entries,
                    "partial": value.partial}),
                Err(reason) => json!({"unavailable": missing(reason)}),
            },
        })),
    })
}

pub(super) fn count(count: scoop_profile::Count) -> Value {
    match count {
        scoop_profile::Count::Observed { value, partial } => {
            json!({"count": value, "partial": partial})
        }
        scoop_profile::Count::Missing(reason) => json!({"count": null, "missing": missing(reason)}),
    }
}

fn missing(reason: scoop_profile::MissingCount) -> &'static str {
    use scoop_profile::MissingCount::*;
    match reason {
        MissingBody => "missing-body",
        BodyChanged => "body-changed",
        NotEmitted => "not-emitted",
        UnmatchedContext => "unmatched-inline-context",
        GeneratedContext => "generated-inline-context",
        MissingRecord => "missing-record",
        ZeroEntry => "zero-entry",
        InconsistentFlow => "inconsistent-flow",
        InvalidDifference => "invalid-difference",
        Overflow => "overflow",
    }
}

fn cost(cost: InlineCost) -> Value {
    json!({"execution": cost.execution, "size": cost.size,
        "growth": cost.growth, "net_growth": cost.net_growth, "complexity": cost.complexity,
        "benefit": {"call": cost.benefit.call, "abi": cost.benefit.abi, "loop_dispatch": cost.benefit.loop_dispatch,
            "simplification": cost.benefit.simplification, "projection": cost.benefit.projection},
        "weighted_benefit": cost.weighted_benefit, "penalty": cost.penalty})
}

pub(super) fn allocation_kind(kind: AllocationKind) -> &'static str {
    match kind {
        AllocationKind::Box => "box",
        AllocationKind::Closure => "closure",
        AllocationKind::Class => "class",
    }
}

pub(super) fn allocation(outcome: AllocationOutcome) -> Value {
    let reason = match outcome {
        AllocationOutcome::Eliminated => "eliminated",
        AllocationOutcome::MaterializedOnEscape => "materialized-on-escape",
        AllocationOutcome::ReleaseHook => "release-hook",
        AllocationOutcome::Representation => "class-representation",
        AllocationOutcome::AmbiguousSource => "ambiguous-source",
        AllocationOutcome::LoopCarried => "loop-carried-alias",
        AllocationOutcome::NotDominating => "creation-does-not-dominate-use",
        AllocationOutcome::UnreplacedUses {
            reads,
            replacements,
        } => {
            return json!({
                "reason": "unreplaced-uses", "reads": reads, "replacements": replacements,
            });
        }
    };
    json!({"reason": reason})
}
