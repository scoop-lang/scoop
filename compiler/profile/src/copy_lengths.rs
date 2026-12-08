//! Exact short sizes and residual mass for one dynamic memory-copy site.

use crate::Count;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Serialize)]
pub struct CopyLengths {
    pub sizes: BTreeMap<u64, u64>,
    pub other: u64,
    pub partial: bool,
}

impl CopyLengths {
    pub(crate) fn include(
        &mut self,
        total: Count,
        bins: Option<&BTreeMap<u64, u64>>,
    ) -> Result<(), String> {
        let Count::Observed {
            value,
            partial: false,
        } = total
        else {
            self.partial = true;
            return Ok(());
        };
        if bins.is_none_or(BTreeMap::is_empty) && value != 0 {
            self.partial = true;
        }
        let mut other = value;
        for (&size, &n) in bins.into_iter().flatten() {
            // LLVM pools 9..15, 17..31, etc. and every size above 512.
            if size <= 8 || (size <= 512 && size.is_power_of_two()) {
                other = other
                    .checked_sub(n)
                    .ok_or("memory size counts exceed site executions")?;
                let entry = self.sizes.entry(size).or_default();
                *entry = entry.checked_add(n).ok_or("memory size count overflow")?;
            }
        }
        self.other = self
            .other
            .checked_add(other)
            .ok_or("memory size count overflow")?;
        Ok(())
    }

    pub fn preferred(&self) -> Option<(u64, u128, u128)> {
        let (&size, &hits) = self
            .sizes
            .iter()
            .filter(|(size, _)| **size <= 64)
            .max_by_key(|(_, n)| *n)?;
        let total =
            u128::from(self.other) + self.sizes.values().map(|&n| u128::from(n)).sum::<u128>();
        let hits = u128::from(hits);
        (!self.partial && hits >= 32 && hits >= total - total / 10).then_some((
            size,
            hits,
            total - hits,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ranges_and_missing_records_cannot_supply_an_exact_size() {
        let mut sizes = CopyLengths::default();
        let count = |value| Count::Observed {
            value,
            partial: false,
        };
        sizes
            .include(
                count(100),
                Some(&BTreeMap::from([(16, 90), (17, 9), (513, 1)])),
            )
            .unwrap();
        assert_eq!(sizes.preferred(), Some((16, 90, 10)));
        assert_eq!(sizes.other, 10);
        sizes.include(count(0), None).unwrap();
        assert_eq!(sizes.preferred(), Some((16, 90, 10)));
        sizes
            .include(Count::Missing(crate::MissingCount::MissingRecord), None)
            .unwrap();
        assert!(sizes.preferred().is_none());
        assert!(
            CopyLengths::default()
                .include(count(4), Some(&BTreeMap::from([(16, 5)])))
                .is_err()
        );
    }
}
