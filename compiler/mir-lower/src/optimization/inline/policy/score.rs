//! Compare removable boundary work with the cost of this expansion.

use super::Cost;
use crate::optimization::inline::summary::Summary;
use scoop_mir::BlockId;
use scoop_mir::optimization_report::{InlineBenefit, InlineCost, InlineHeat};
use std::collections::HashMap;

pub(in crate::optimization::inline) struct Growth {
    base: usize,
    spent: usize,
    regions: HashMap<Option<BlockId>, usize>,
}

impl Growth {
    pub(in crate::optimization::inline) fn new(size: usize, base: usize) -> Self {
        Self {
            base: (size / 2 + base).min(384),
            spent: 0,
            regions: HashMap::new(),
        }
    }

    pub(in crate::optimization::inline) fn remaining(&self, heat: InlineHeat) -> usize {
        self.region_remaining(heat).min(self.caller_remaining())
    }

    pub(in crate::optimization::inline) fn caller_remaining(&self) -> usize {
        (self.base * 8).saturating_sub(self.spent)
    }

    pub(in crate::optimization::inline) fn region_remaining(&self, heat: InlineHeat) -> usize {
        let factor = if heat.numerator as u128 >= 16 * heat.denominator as u128 {
            4
        } else if heat.numerator as u128 >= 4 * heat.denominator as u128 {
            2
        } else {
            1
        };
        (self.base * factor).saturating_sub(*self.regions.get(&heat.loop_header).unwrap_or(&0))
    }

    pub(in crate::optimization::inline) fn charge(&mut self, growth: usize, heat: InlineHeat) {
        self.charge_region(growth, growth, heat);
    }

    pub(in crate::optimization::inline) fn charge_region(
        &mut self,
        growth: usize,
        region: usize,
        heat: InlineHeat,
    ) {
        self.spent += growth;
        *self.regions.entry(heat.loop_header).or_default() += region;
    }
}

pub(in crate::optimization::inline) struct Site {
    pub heat: InlineHeat,
    pub caller_size: usize,
    pub result_used: bool,
}

pub(in crate::optimization::inline) fn assess(
    summary: &Summary,
    cost: Cost,
    complexity: usize,
    simplification: usize,
    projection: usize,
    site: &Site,
) -> InlineCost {
    // No credit for GC roots, entry polls or for a dispatch already resolved.
    let benefit = InlineBenefit {
        call: super::DIRECT_CALL,
        loop_dispatch: 0,
        abi: summary.parameter_copies * 2
            + summary.return_copy * if site.result_used { 2 } else { 1 },
        simplification,
        projection,
    };
    let net_growth = cost.size.saturating_sub(super::DIRECT_CALL);
    // Cold code still occupies space and consumes the full growth allowance.
    let size_penalty = regional_size(cost);
    let penalty = size_penalty + 2 * complexity + net_growth * site.caller_size / 512;
    InlineCost {
        execution: cost.execution,
        size: cost.size,
        net_growth,
        growth: net_growth.max(1),
        complexity,
        benefit,
        weighted_benefit: weighted_benefit(benefit, site.heat),
        penalty,
    }
}

pub(in crate::optimization::inline) fn regional_size(cost: Cost) -> usize {
    let size = cost.size.saturating_sub(super::DIRECT_CALL);
    let hot = cost.execution.saturating_sub(super::DIRECT_CALL).min(size);
    (size + 3 * hot).div_ceil(4)
}

pub(in crate::optimization::inline) fn weighted_benefit(
    benefit: InlineBenefit,
    heat: InlineHeat,
) -> usize {
    (base_benefit(benefit) as u128 * u128::from(heat.numerator) / u128::from(heat.denominator))
        .min(usize::MAX as u128) as usize
}

fn base_benefit(benefit: InlineBenefit) -> usize {
    (benefit.call
        + benefit.loop_dispatch
        + benefit.abi
        + benefit.simplification
        + benefit.projection)
        * 4
}

/// A hot site has already received its loop multiplier in the ordinary score.
pub(in crate::optimization::inline) fn advised(
    cost: InlineCost,
    heat: InlineHeat,
    remaining: usize,
) -> bool {
    let body = Cost {
        size: cost.size,
        execution: cost.execution,
    };
    heat.numerator >= heat.denominator
        && cost.growth <= remaining
        && cost.weighted_benefit + base_benefit(cost.benefit)
            >= regional_size(body) + 2 * cost.complexity
}
