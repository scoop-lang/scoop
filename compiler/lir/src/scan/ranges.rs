use crate::{RefScan, ScalarLayout};

use super::RefScanValidationError as Error;

/// The count is a runtime integer field. Its size and alignment do not
/// follow either the reference slot or the target's address width.
#[derive(Clone, Copy)]
pub(super) struct Fields {
    pub reference: ScalarLayout,
    pub length: ScalarLayout,
}

impl Fields {
    pub(super) fn validate(self, scan: &RefScan, extent: u64, alignment: u64) -> Result<(), Error> {
        if !matches!(scan, RefScan::None)
            && (alignment < self.reference.alignment_bytes() || !alignment.is_power_of_two())
        {
            return Err(Error::MisalignedStorage { alignment });
        }
        let mut ranges = Vec::new();
        self.collect(scan, extent, alignment, &mut ranges)?;
        ranges.sort_unstable();
        if ranges.windows(2).any(|pair| pair[0].1 > pair[1].0) {
            return Err(Error::OverlappingRanges);
        }
        Ok(())
    }

    fn collect(
        self,
        scan: &RefScan,
        extent: u64,
        alignment: u64,
        ranges: &mut Vec<(u64, u64)>,
    ) -> Result<(), Error> {
        match scan {
            RefScan::None => {}
            RefScan::References(offsets) => {
                for offset in offsets {
                    ranges.push(range(
                        *offset,
                        self.reference.size_bytes(),
                        self.reference.alignment_bytes(),
                        extent,
                    )?);
                }
            }
            RefScan::Sequence(parts) => {
                for part in parts {
                    self.collect(part, extent, alignment, ranges)?;
                }
            }
            RefScan::Array {
                length_offset,
                first_element_offset,
                stride,
                element,
            } => {
                if alignment < self.length.alignment_bytes() {
                    return Err(Error::MisalignedStorage { alignment });
                }
                let length = range(
                    *length_offset,
                    self.length.size_bytes(),
                    self.length.alignment_bytes(),
                    extent,
                )?;
                let first = range(
                    *first_element_offset,
                    0,
                    self.reference.alignment_bytes(),
                    extent,
                )?;
                if first.0 < length.1 {
                    return Err(Error::ArrayPrefixOverlap);
                }
                if !stride
                    .get()
                    .is_multiple_of(self.reference.alignment_bytes())
                {
                    return Err(Error::MisalignedArrayStride {
                        stride: stride.get(),
                    });
                }
                self.validate(
                    element.as_ref_scan(),
                    stride.get(),
                    self.reference.alignment_bytes(),
                )?;
                ranges.push(length);
                // The count is dynamic: reserve the entire possible payload, even
                // when the currently described minimum extent contains no element.
                if first.0 < extent {
                    ranges.push((first.0, extent));
                }
            }
        }
        Ok(())
    }
}

fn range(offset: u64, size: u64, alignment: u64, extent: u64) -> Result<(u64, u64), Error> {
    if !offset.is_multiple_of(alignment) {
        return Err(Error::MisalignedReference { offset });
    }
    let end = offset.checked_add(size).ok_or(Error::OffsetOverflow)?;
    if end > extent {
        return Err(Error::OutOfBounds {
            offset,
            size,
            extent,
        });
    }
    Ok((offset, end))
}
