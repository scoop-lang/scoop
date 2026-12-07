//! Execution-weighted distribution of measured physical basic blocks.

use std::collections::BTreeMap;

use serde::Serialize;

#[derive(Debug, Default)]
pub(crate) struct BlockHistogram {
    frequencies: BTreeMap<u64, u64>,
    missing: u64,
    max_internal_count: u64,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct ProgramSummary {
    pub measured_blocks: u64,
    pub missing_blocks: u64,
    pub zero_blocks: u64,
    /// Absent if the total exceeds the LLVM summary's 64-bit range.
    pub total_count: Option<u64>,
    pub max_count: u64,
    pub max_internal_count: u64,
    pub measured_functions: u64,
    pub max_function_count: u64,
    pub percentiles: Vec<BlockPercentile>,
    pub hot_threshold: Option<u64>,
    pub cold_threshold: Option<u64>,
}

/// One cumulative execution-mass percentile, shared with LLVM codegen.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct BlockPercentile {
    pub cutoff: u32,
    pub min_count: u64,
    pub blocks: u64,
}

const CUTOFFS: [u32; 16] = [
    10_000, 100_000, 200_000, 300_000, 400_000, 500_000, 600_000, 700_000, 800_000, 900_000,
    950_000, 990_000, 999_000, 999_900, 999_990, 999_999,
];

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HeatClass {
    Cold,
    Normal,
    Hot,
}

/// Preference for an already legal, fixed-extent reference read kernel.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum LoopUnroll {
    Compact,
    Eight,
}

impl LoopUnroll {
    pub const fn factor(self) -> u32 {
        match self {
            Self::Compact => 1,
            Self::Eight => 8,
        }
    }

    pub fn choose(entries: u64, backedges: u64, heat: HeatClass) -> Option<Self> {
        let entries = u128::from(entries);
        let backedges = u128::from(backedges);
        if heat == HeatClass::Cold || backedges < 4 * entries {
            Some(Self::Compact)
        } else if heat == HeatClass::Hot && entries > 0 && backedges >= 64 * entries {
            Some(Self::Eight)
        } else {
            None
        }
    }
}

impl ProgramSummary {
    pub fn classify(&self, count: u64) -> Option<HeatClass> {
        Some(if count >= self.hot_threshold? {
            HeatClass::Hot
        } else if count <= self.cold_threshold? {
            HeatClass::Cold
        } else {
            HeatClass::Normal
        })
    }
}

impl BlockHistogram {
    pub fn add(&mut self, count: Option<u64>, is_entry: bool) {
        match count {
            Some(count) => {
                *self.frequencies.entry(count).or_default() += 1;
                if !is_entry {
                    self.max_internal_count = self.max_internal_count.max(count);
                }
            }
            None => self.missing += 1,
        }
    }

    pub fn finish(self) -> ProgramSummary {
        let total: u128 = self
            .frequencies
            .iter()
            .map(|(&count, &blocks)| u128::from(count) * u128::from(blocks))
            .sum();
        let mut frequencies = self.frequencies.iter().rev();
        let mut cumulative = 0_u128;
        let mut min_count = 0;
        let mut blocks = 0;
        let mut percentiles = Vec::new();
        if total > 0 {
            for cutoff in CUTOFFS {
                // Round up, including all blocks tied at the boundary.
                let scale = 1_000_000;
                let fraction = u128::from(cutoff);
                let target =
                    (total / scale) * fraction + ((total % scale) * fraction).div_ceil(scale);
                while cumulative < target {
                    let (&count, &frequency) = frequencies.next().expect("cutoff is at most 100%");
                    cumulative += u128::from(count) * u128::from(frequency);
                    blocks += frequency;
                    min_count = count;
                }
                percentiles.push(BlockPercentile {
                    cutoff,
                    min_count,
                    blocks,
                });
            }
        }
        let threshold = |cutoff| {
            percentiles
                .iter()
                .find(|p| p.cutoff == cutoff)
                .map(|p| p.min_count)
        };
        ProgramSummary {
            measured_blocks: self.frequencies.values().sum(),
            missing_blocks: self.missing,
            zero_blocks: self.frequencies.get(&0).copied().unwrap_or(0),
            total_count: total.try_into().ok(),
            max_count: self
                .frequencies
                .last_key_value()
                .map_or(0, |(&count, _)| count),
            max_internal_count: self.max_internal_count,
            hot_threshold: threshold(990_000),
            cold_threshold: threshold(999_999),
            percentiles,
            ..Default::default()
        }
    }
}
