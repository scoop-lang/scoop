//! Native layout shared by generated accesses, runtime compilation and linking.
//! Collector policy and tuning do not affect the layout.

pub const REGION_SHIFT: u32 = 24;
pub const CHUNK_SHIFT: u32 = 16;
pub const LINE_SHIFT: u32 = 7;
pub const WORD_SHIFT: u32 = (size_of::<u64>() as u32).ilog2();
pub const BITMAP_SHIFT: u32 = u64::BITS.ilog2();
pub const PIN_INDEX_SHIFT: u32 = 15;
pub const SMALL_SIZE_MASK: u64 = (1 << PIN_INDEX_SHIFT) - (1 << WORD_SHIFT);
pub const REGION_MASK: u64 = !((1 << REGION_SHIFT) - 1);
pub const LINE_BYTES: u64 = 1 << LINE_SHIFT;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImmixLayout {
    block_shift: u32,
    card_shift: u32,
}

impl ImmixLayout {
    pub const DEFAULT: Self = Self::new(15, 9);

    pub const fn new(block_shift: u32, card_shift: u32) -> Self {
        // At least one full line-bitmap word per block. The incremental
        // snapshot of a dirty group must fit in one u64.
        assert!(block_shift >= LINE_SHIFT + BITMAP_SHIFT && block_shift <= PIN_INDEX_SHIFT);
        assert!(card_shift >= 8 && card_shift <= 9 && block_shift - card_shift <= BITMAP_SHIFT);
        Self {
            block_shift,
            card_shift,
        }
    }

    pub const fn block_shift(self) -> u32 {
        self.block_shift
    }
    pub const fn card_shift(self) -> u32 {
        self.card_shift
    }
    pub const fn group_shift(self) -> u32 {
        self.block_shift - self.card_shift
    }
    pub const fn regular_max(self) -> u64 {
        (1 << self.block_shift) - LINE_BYTES
    }

    /// The module header and the native ABI contract use the same version.
    /// The default geometry is represented by the low sixteen bits.
    pub(crate) const fn abi_version(self, base: u16) -> u32 {
        let geometry = if self.block_shift == Self::DEFAULT.block_shift
            && self.card_shift == Self::DEFAULT.card_shift
        {
            0
        } else {
            (self.block_shift << 24) | (self.card_shift << 16)
        };
        geometry | base as u32
    }
}

/// Selected when building the native toolchain, independent of the host.
pub const IMMIX: ImmixLayout = ImmixLayout::new(
    if cfg!(feature = "gc-max-block-8k") {
        13
    } else if cfg!(feature = "gc-max-block-16k") {
        14
    } else {
        ImmixLayout::DEFAULT.block_shift()
    },
    if cfg!(feature = "gc-card-256") {
        8
    } else {
        ImmixLayout::DEFAULT.card_shift()
    },
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageMapLayout {
    pub radix_bits: u32,
    pub levels: u32,
}

impl PageMapLayout {
    pub const fn for_pointer_bytes(bytes: u32) -> Self {
        let levels = match bytes {
            4 => 2,
            8 => 4,
            _ => panic!("unsupported native pointer width"),
        };
        let index_bits = bytes * u8::BITS - CHUNK_SHIFT;
        assert!(index_bits.is_multiple_of(levels));
        Self {
            radix_bits: index_bits / levels,
            levels,
        }
    }

    pub fn shifts(self) -> impl Iterator<Item = u64> {
        (0..self.levels)
            .rev()
            .map(move |i| u64::from(CHUNK_SHIFT + i * self.radix_bits))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_capacity_and_card_group_change_independently() {
        let mut versions = std::collections::BTreeSet::new();
        for (layout, max, cards) in [
            (ImmixLayout::DEFAULT, 32640, 64),
            (ImmixLayout::new(14, 9), 16256, 32),
            (ImmixLayout::new(14, 8), 16256, 64),
            (ImmixLayout::new(13, 9), 8064, 16),
        ] {
            assert_eq!(layout.regular_max(), max);
            assert_eq!(1 << layout.group_shift(), cards);
            assert_eq!(max & SMALL_SIZE_MASK, max);
            assert!(versions.insert(layout.abi_version(39)));
        }
        assert_eq!(ImmixLayout::DEFAULT.abi_version(39), 39);
    }

    #[test]
    fn page_map_uses_the_target_address_width() {
        for (width, expected) in [(4, &[24, 16][..]), (8, &[52, 40, 28, 16][..])] {
            assert!(
                PageMapLayout::for_pointer_bytes(width)
                    .shifts()
                    .eq(expected.iter().copied())
            );
        }
    }
}
