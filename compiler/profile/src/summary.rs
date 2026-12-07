//! Execution-weighted distribution of measured physical basic blocks.

use std::collections::BTreeMap;

use serde::Serialize;

#[derive(Debug, Default)]
pub(crate) struct BlockHistogram {
    frequencies: BTreeMap<u64, u64>,
    missing: u64,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct ProgramSummary {
    pub measured_blocks: u64,
    pub missing_blocks: u64,
    pub zero_blocks: u64,
    /// Absent if the total exceeds the LLVM summary's 64-bit range.
    pub total_count: Option<u64>,
    pub max_count: u64,
    pub hot_threshold: Option<u64>,
    pub cold_threshold: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HeatClass {
    Cold,
    Normal,
    Hot,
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
    pub fn add(&mut self, count: Option<u64>) {
        match count {
            Some(count) => *self.frequencies.entry(count).or_default() += 1,
            None => self.missing += 1,
        }
    }

    pub fn finish(self) -> ProgramSummary {
        let total: u128 = self
            .frequencies
            .iter()
            .map(|(&count, &blocks)| u128::from(count) * u128::from(blocks))
            .sum();
        // Take the ceiling so a positive distribution always includes a block.
        let threshold = |millionths: u128| {
            if total == 0 {
                return None;
            }
            let target = (total / 1_000_000) * millionths
                + ((total % 1_000_000) * millionths).div_ceil(1_000_000);
            let mut cumulative = 0;
            self.frequencies.iter().rev().find_map(|(&count, &blocks)| {
                cumulative += u128::from(count) * u128::from(blocks);
                (cumulative >= target).then_some(count)
            })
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
            hot_threshold: threshold(990_000),
            cold_threshold: threshold(999_999),
        }
    }
}
