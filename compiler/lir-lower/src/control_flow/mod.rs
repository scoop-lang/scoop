//! Shared CFG simplification before target-specific sites and handlers.

use std::collections::HashSet;

use la_arena::{Arena, Idx};
use lir::dataflow::{ValueSlot as LiveValue, visit_instruction_defs, visit_instruction_uses};
use scoop_lir as lir;

mod constants;

/// Detached EH or continuation blocks must be removed before assigning
/// target-specific identities. Remap additional block references only when
/// the arena has actually changed.
pub(crate) fn normalize<E>(
    function: &mut lir::Function<E>,
    remap: impl FnOnce(&[Option<lir::BlockId>]),
) {
    constants::fold_constant_branches(function);
    let mut reachable = vec![false; function.blocks.len()];
    let mut worklist = vec![function.entry];
    while let Some(block_id) = worklist.pop() {
        let index = arena_index(block_id);
        if reachable[index] {
            continue;
        }
        reachable[index] = true;
        worklist.extend(function.blocks[block_id].terminator.successors());
    }

    if reachable.iter().all(|reachable| *reachable) {
        return;
    }

    let old_blocks = std::mem::take(&mut function.blocks);
    let mut new_blocks = Arena::with_capacity(reachable.iter().filter(|value| **value).count());
    let mut block_map = vec![None; reachable.len()];
    for (old_id, block) in old_blocks {
        if reachable[arena_index(old_id)] {
            let new_id = new_blocks.alloc(block);
            block_map[arena_index(old_id)] = Some(new_id);
        }
    }

    function.entry = remap_block(function.entry, &block_map);
    for block in new_blocks.values_mut() {
        remap_block_targets(block, &block_map);
    }
    function.blocks = new_blocks;
    remap(&block_map);
}

fn remap_block(old: lir::BlockId, block_map: &[Option<lir::BlockId>]) -> lir::BlockId {
    block_map[arena_index(old)].expect("every edge from a reachable block is reachable")
}

fn remap_block_targets(block: &mut lir::BasicBlock, block_map: &[Option<lir::BlockId>]) {
    match &mut block.terminator {
        lir::Terminator::Br(target) => *target = remap_block(*target, block_map),
        lir::Terminator::WasmTry {
            normal: then_block,
            unwind: else_block,
            ..
        }
        | lir::Terminator::CondBr {
            then_block,
            else_block,
            ..
        } => {
            *then_block = remap_block(*then_block, block_map);
            *else_block = remap_block(*else_block, block_map);
        }
        lir::Terminator::Switch {
            cases, otherwise, ..
        } => {
            for (_, target) in cases {
                *target = remap_block(*target, block_map);
            }
            *otherwise = remap_block(*otherwise, block_map);
        }
        lir::Terminator::Invoke { site } => match site {
            lir::InvokeSite::Managed(site) => {
                site.normal = remap_block(site.normal, block_map);
                site.unwind = remap_block(site.unwind, block_map);
            }
            lir::InvokeSite::NoGc(site) => {
                site.normal = remap_block(site.normal, block_map);
                site.unwind = remap_block(site.unwind, block_map);
            }
        },

        lir::Terminator::Return { .. }
        | lir::Terminator::Resume { .. }
        | lir::Terminator::Unreachable => {}
    }
}

pub(crate) fn arena_index<T>(id: Idx<T>) -> usize {
    id.into_raw().into_u32() as usize
}
