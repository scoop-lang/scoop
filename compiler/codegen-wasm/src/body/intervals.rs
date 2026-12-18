//! Allocate whole component ranges so projections keep their offsets.
//! A slot occupies its entire first-to-last interval, including any
//! live-through blocks, even when an edge jumps backwards in this order.
use super::*;
use lir::dataflow::{self, ValueSlot};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

fn intervals(function: &lir::Function<Execution>) -> Vec<(usize, usize, ValueSlot)> {
    // Wasm operations carry their call operands directly.
    let calls = lir::CallTargets::default();
    let live = dataflow::block_liveness(&function.blocks, &calls, &Default::default());
    let mut spans = HashMap::new();
    let mut mark = |position, slot| {
        if !matches!(slot, ValueSlot::Param(_)) {
            spans.entry(slot).or_insert((position, position)).1 = position;
        }
    };
    let mut position = 0;
    for id in function.reverse_postorder() {
        let index = id.into_raw().into_u32() as usize;
        let block = &function.blocks[id];
        for &slot in &live.live_in[index] {
            mark(position, slot);
        }
        for op in &block.instructions {
            dataflow::visit_instruction_uses(op, &calls, |v| {
                if let Some(slot) = ValueSlot::from_value(v) {
                    mark(position, slot);
                }
            });
            dataflow::visit_instruction_defs(op, |slot| mark(position, slot));
            position += 1;
        }
        dataflow::visit_terminator_uses(&block.terminator, &calls, |v| {
            if let Some(slot) = ValueSlot::from_value(v) {
                mark(position, slot);
            }
        });
        for (_, defined) in block.terminator.successor_edges() {
            if let Some(slot) = defined {
                mark(position, slot);
            }
        }
        for &slot in &live.live_out[index] {
            mark(position, slot);
        }
        position += 1;
    }
    let mut intervals: Vec<_> = spans
        .into_iter()
        .map(|(slot, (start, end))| (start, end, slot))
        .collect();
    intervals.sort_unstable();
    intervals
}

#[derive(Default)]
struct Slots {
    // Earliest last use first, with slot number as a deterministic tie-breaker.
    groups: HashMap<Vec<Component>, BinaryHeap<Reverse<(usize, u32)>>>,
}

impl Slots {
    fn assign(
        &mut self,
        parts: &[Component],
        start: usize,
        end: usize,
        allocate: impl FnOnce() -> Result<Range<u32>, Error>,
    ) -> Result<Range<u32>, Error> {
        if parts.is_empty() {
            return Ok(0..0);
        }
        let group = self.groups.entry(parts.to_vec()).or_default();
        if let Some(mut head) = group.peek_mut()
            && let Reverse((last, slot)) = *head
            && last < start
        {
            *head = Reverse((end, slot));
            return Ok(slot..slot + index(parts.len())?);
        }
        let range = allocate()?;
        group.push(Reverse((end, range.start)));
        Ok(range)
    }
}

impl Writer<'_> {
    pub(super) fn allocate_values(&mut self) -> Result<(), Error> {
        let mut slots = Slots::default();
        for (first, last, slot) in intervals(self.function) {
            match slot {
                ValueSlot::Local(id) => {
                    if let Place::Components(parts) = self.place(id)? {
                        let range = slots.assign(parts, first, last, || self.components(parts))?;
                        self.locals.insert(id, range);
                    }
                }
                ValueSlot::Temp(id) => {
                    let parts = components(self.info.target.layout, &self.function.temps[id].ty)
                        .map_err(|message| Error::InvalidBody(message.into()))?;
                    let range = slots.assign(&parts, first, last, || self.components(&parts))?;
                    self.temps.insert(id, range);
                }
                ValueSlot::Param(_) => unreachable!("parameters have fixed slots"),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuse_requires_disjoint_intervals_and_identical_lanes() {
        let mut slots = Slots::default();
        let mut next = 0;
        let mut assign = |parts: &[Component], start, end| {
            slots
                .assign(parts, start, end, || {
                    let base = next;
                    next += parts.len() as u32;
                    Ok(base..next)
                })
                .unwrap()
        };
        let pair = [Component::I32, Component::F64];
        assert_eq!(assign(&pair, 0, 5), 0..2);
        assert_eq!(assign(&pair, 5, 7), 2..4);
        assert_eq!(assign(&[Component::F64, Component::I32], 6, 9), 4..6);
        assert_eq!(assign(&pair, 6, 12), 0..2);
        assert_eq!(assign(&pair, 8, 10), 2..4);
    }
}
