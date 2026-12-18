//! Liveness of logical values at block boundaries. Edge-specific
//! definitions apply only to the successor that receives the value.
use super::*;
use std::collections::HashSet;

pub struct BlockLiveness {
    pub live_in: Vec<HashSet<ValueSlot>>,
    pub live_out: Vec<HashSet<ValueSlot>>,
}

fn block_index(id: BlockId) -> usize {
    id.into_raw().into_u32() as usize
}

pub fn block_liveness(
    blocks: &Arena<BasicBlock>,
    calls: &CallTargets,
    owners: &HashSet<ValueSlot>,
) -> BlockLiveness {
    let block_count = blocks.len();
    let mut uses = vec![HashSet::new(); block_count];
    let mut defs = vec![HashSet::new(); block_count];
    let mut successors = vec![Vec::new(); block_count];

    for (id, block) in blocks.iter() {
        let index = block_index(id);
        let mut block_defs = HashSet::new();
        let mut block_uses = HashSet::new();
        for instruction in &block.instructions {
            visit_instruction_uses(instruction, calls, |value| {
                if let Some(value) = ValueSlot::from_value(value)
                    && !block_defs.contains(&value)
                {
                    block_uses.insert(value);
                }
            });
            visit_instruction_defs(instruction, |value| {
                block_defs.insert(value);
            });
        }
        visit_terminator_uses(&block.terminator, calls, |value| {
            if let Some(value) = ValueSlot::from_value(value)
                && !block_defs.contains(&value)
            {
                block_uses.insert(value);
            }
        });
        uses[index] = block_uses;
        defs[index] = block_defs;
        successors[index] = block.terminator.successor_edges().collect();
    }

    let mut live_in = vec![HashSet::new(); block_count];
    let mut live_out = vec![HashSet::new(); block_count];
    loop {
        let mut changed = false;
        for index in (0..block_count).rev() {
            let mut next_out = owners.clone();
            for &(successor, defined) in &successors[index] {
                next_out.extend(
                    live_in[block_index(successor)]
                        .iter()
                        .copied()
                        .filter(|value| Some(*value) != defined),
                );
            }
            let mut next_in = uses[index].clone();
            next_in.extend(next_out.difference(&defs[index]).copied());
            if next_out != live_out[index] || next_in != live_in[index] {
                live_out[index] = next_out;
                live_in[index] = next_in;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    BlockLiveness { live_in, live_out }
}
