use super::*;

const ENTRY_WORK_LIMIT: usize = 64;

/// Canonicalize the final LIR CFG before assigning any safepoint identity.
/// MIR lowering can leave detached EH and coroutine continuation blocks after
/// control-flow simplification. LLVM is allowed to delete those blocks, so
/// retaining them would make the supposedly exact LIR statepoint manifest
/// describe code that cannot occur in the emitted image.
pub(super) fn prune_unreachable_blocks(lowered: &mut LoweredFunction) {
    let LoweredFunction {
        function,
        loop_header_polls,
        ..
    } = lowered;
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
    *loop_header_polls = loop_header_polls
        .iter()
        .filter_map(|target| {
            block_map[arena_index(target.block())].map(MappedLoopHeaderPollTarget::new)
        })
        .collect();
    function.blocks = new_blocks;
}

pub(super) fn remap_block(old: lir::BlockId, block_map: &[Option<lir::BlockId>]) -> lir::BlockId {
    block_map[arena_index(old)].expect("every edge from a reachable block is reachable")
}

pub(super) fn remap_block_targets(block: &mut lir::BasicBlock, block_map: &[Option<lir::BlockId>]) {
    match &mut block.terminator {
        lir::Terminator::Br(target) => *target = remap_block(*target, block_map),
        lir::Terminator::CondBr {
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

pub(super) fn insert_polls(
    function: &mut lir::Function,
    loop_header_polls: &[MappedLoopHeaderPollTarget],
    sites: &mut PendingSafepointSites,
    planned: &lir::ScoopAbiSignature,
    entry_kind: Option<lir::ManagedPollKind>,
) {
    if function.gc_effect == lir::GcEffect::NoGc {
        return;
    }
    let mut poll_blocks = vec![None; function.blocks.len()];
    for target in loop_header_polls {
        poll_blocks[arena_index(target.block())] = Some(lir::ManagedPollKind::Full);
    }
    if let Some(kind) = entry_kind
        && !(kind == lir::ManagedPollKind::Full
            && !loop_header_polls.is_empty()
            && reaches_header_after_scalar_stores(function, &poll_blocks))
    {
        poll_blocks[arena_index(function.entry)] = Some(kind);
    }
    if poll_blocks.iter().all(Option::is_none) {
        return;
    }
    let signature = function
        .call_targets
        .void_signatures
        .alloc(lir::VoidCallSignature::new(
            planned.arguments().to_vec(),
            planned.calling_convention(),
        ));
    let poll_target = function
        .call_targets
        .managed_targets
        .void
        .alloc(lir::CallTarget {
            destination: lir::ManagedCallDestination::runtime(
                lir::ManagedRuntimeFunction::Safepoint,
            ),
            signature,
        });
    let entry_prefix = if entry_kind == Some(lir::ManagedPollKind::Full)
        && poll_blocks[arena_index(function.entry)].is_some()
        && !loop_header_polls
            .iter()
            .any(|target| target.block() == function.entry)
    {
        entry_projection_prefix(function)
    } else {
        0
    };
    for (block_id, block) in function.blocks.iter_mut() {
        let Some(kind) = poll_blocks[arena_index(block_id)] else {
            continue;
        };
        let after_pad = usize::from(matches!(
            block.instructions.first(),
            Some(lir::Instruction::LandingPad { .. } | lir::Instruction::CleanupPad { .. })
        ));
        let insertion = if block_id == function.entry {
            after_pad.max(entry_prefix)
        } else {
            after_pad
        };
        block.instructions.insert(
            insertion,
            lir::Instruction::ManagedPoll {
                site: lir::ManagedPollSite {
                    kind,
                    target: poll_target,
                    safepoint: sites.allocate(lir::SafepointSiteRole::ManagedPoll),
                    live: lir::StatepointLiveSet::default(),
                },
            },
        );
    }
}

/// Keep only the extracted fields live at the handshake. Stores here write
/// ordinary function-local slots. No user memory, calls, or control flow
/// may intervene between parameter reception and the poll.
fn entry_projection_prefix(function: &lir::Function) -> usize {
    let entry = &function.blocks[function.entry];
    let mut params = HashSet::new();
    let mut projected = HashSet::new();
    let mut prefix = 0;
    for instruction in entry.instructions.iter().take(ENTRY_WORK_LIMIT) {
        match instruction {
            lir::Instruction::ExtractValue {
                aggregate: lir::Value::Param(id),
                out,
                ..
            } if matches!(
                function.signature.arguments()[*id as usize].logical_storage_type(),
                lir::LirType::Struct(_) | lir::LirType::Aggregate(_) | lir::LirType::Enum(_)
            ) && function.signature.arguments()[*id as usize]
                .scan()
                .contains_reference() =>
            {
                params.insert(*id);
                projected.insert(*out);
            }
            lir::Instruction::ExtractValue {
                aggregate: lir::Value::Temp(id),
                out,
                ..
            } if projected.contains(id) => {
                projected.insert(*out);
            }
            lir::Instruction::Store {
                value: lir::Value::Temp(id),
                local,
            } if projected.contains(id)
                && matches!(
                    function.locals[*local].storage(),
                    lir::LocalStorage::NonZero(_)
                ) => {}
            _ => break,
        }
        prefix += 1;
    }
    if prefix == 0 {
        return 0;
    }
    for (id, block) in function.blocks.iter() {
        let mut whole = false;
        let mut observe = |value| {
            whole |= matches!(value, lir::Value::Param(id) if params.contains(&id));
        };
        let start = if id == function.entry { prefix } else { 0 };
        for inst in block.instructions.iter().skip(start) {
            visit_instruction_uses(inst, &function.call_targets, &mut observe);
        }
        visit_terminator_uses(&block.terminator, &function.call_targets, &mut observe);
        if whole {
            return 0;
        }
    }
    prefix
}

/// The marked header polls before testing its condition, including on zero trips.
fn reaches_header_after_scalar_stores(
    function: &lir::Function,
    polls: &[Option<lir::ManagedPollKind>],
) -> bool {
    use lir::LirType as T;
    let mut current = function.entry;
    let mut remaining = ENTRY_WORK_LIMIT;
    while polls[arena_index(current)].is_none() {
        let block = &function.blocks[current];
        let lir::Terminator::Br(next) = block.terminator else {
            return false;
        };
        let Some(left) = remaining.checked_sub(block.instructions.len() + 1) else {
            return false;
        };
        if !block.instructions.iter().all(|instruction| {
            matches!(instruction, lir::Instruction::Store { local, .. } if matches!(
                function.locals[*local].ty(),
                T::I1 | T::I8 | T::I16 | T::I32 | T::I64 | T::F32 | T::F64
            ))
        }) {
            return false;
        }
        remaining = left;
        current = next;
    }
    true
}
