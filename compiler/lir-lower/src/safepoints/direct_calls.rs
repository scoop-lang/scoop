//! Select a poll-free protocol only for direct calls to bounded strong definitions.

use super::*;
use la_arena::Idx;
use std::collections::VecDeque;

pub(super) fn specialize(
    context: &LoweringContext,
    functions: &mut [LoweredFunction],
    structs: &lir::StructDefs,
    enums: &lir::EnumDefs,
) -> StorageResult<Vec<bool>> {
    let mut dependents = vec![Vec::new(); functions.len()];
    let mut remaining = vec![0; functions.len()];
    let mut costs = vec![0usize; functions.len()];
    let mut pending = VecDeque::new();
    for (i, lowered) in functions.iter().enumerate() {
        let function = &lowered.function;
        if !lowered.loop_header_polls.is_empty() || !is_strong(function) {
            continue;
        }
        let Some(summary) = leaf::summary(context, function, structs, enums, true)? else {
            continue;
        };
        costs[i] = summary.cost;
        remaining[i] = summary.calls.len();
        if summary.calls.is_empty() {
            pending.push_back(i);
        }
        for callee in summary.calls {
            dependents[callee.into_u32() as usize].push(i);
        }
    }
    let mut leaves = vec![false; functions.len()];
    while let Some(callee) = pending.pop_front() {
        leaves[callee] = true;
        for &caller in &dependents[callee] {
            costs[caller] = costs[caller].saturating_add(costs[callee]);
            remaining[caller] -= 1;
            if remaining[caller] == 0 && costs[caller] <= leaf::INSTRUCTION_LIMIT {
                pending.push_back(caller);
            }
        }
    }
    for lowered in functions {
        if is_strong(&lowered.function) {
            rewrite(&mut lowered.function, &leaves);
        }
    }
    Ok(leaves)
}

fn is_strong(function: &lir::Function) -> bool {
    matches!(
        function
            .execution
            .callable_body
            .identity_record()
            .key()
            .kind(),
        scoop_identity::CallableBodyKeyKind::Strong(_)
    )
}

fn rewrite(function: &mut lir::Function, leaves: &[bool]) {
    let targets = &mut function.execution.call_targets;
    for block in function.blocks.values_mut() {
        for instruction in &mut block.instructions {
            if let lir::Instruction::Call { site } = instruction
                && let lir::CallSite::Managed(old) = site
                && let Some(call) = rebind(&mut old.call, targets, leaves)
            {
                *site = lir::CallSite::NoGc(lir::NoGcCallSite { call });
            }
        }
        if let lir::Terminator::Invoke { site } = &mut block.terminator
            && let lir::InvokeSite::Managed(old) = site
            && let Some(call) = rebind(&mut old.call, targets, leaves)
        {
            *site = lir::InvokeSite::NoGc(lir::NoGcInvokeSite {
                call,
                normal: old.normal,
                unwind: old.unwind,
            });
        }
    }
}

fn bind<S: Copy>(
    source: &lir::CallTarget<lir::ManagedCallDestination, S>,
    targets: &mut Arena<lir::CallTarget<lir::NoGcCallDestination, S>>,
    leaves: &[bool],
) -> Option<Idx<lir::CallTarget<lir::NoGcCallDestination, S>>> {
    let lir::ManagedCallDestination::Local(function) = source.destination else {
        return None;
    };
    if !leaves[function.declaration().into_u32() as usize] {
        return None;
    }
    Some(targets.alloc(lir::CallTarget {
        signature: source.signature,
        destination: lir::NoGcCallDestination::LocalLeaf(function),
    }))
}

fn rebind(
    call: &mut lir::ManagedTypedCall,
    targets: &mut lir::CallTargets,
    leaves: &[bool],
) -> Option<lir::NoGcTypedCall> {
    let from = &targets.managed_targets;
    let to = &mut targets.no_gc_targets;
    Some(match call {
        lir::TypedCall::Void { target, args } => lir::TypedCall::Void {
            target: bind(&from.void[*target], &mut to.void, leaves)?,
            args: std::mem::take(args),
        },
        lir::TypedCall::Direct { target, out, args } => lir::TypedCall::Direct {
            target: bind(&from.direct[*target], &mut to.direct, leaves)?,
            out: *out,
            args: std::mem::take(args),
        },
        lir::TypedCall::ElidedZst { target, out, args } => lir::TypedCall::ElidedZst {
            target: bind(&from.elided_zst[*target], &mut to.elided_zst, leaves)?,
            out: *out,
            args: std::mem::take(args),
        },
        lir::TypedCall::IndirectResult {
            target,
            storage,
            args,
        } => lir::TypedCall::IndirectResult {
            target: bind(
                &from.indirect_result[*target],
                &mut to.indirect_result,
                leaves,
            )?,
            storage: *storage,
            args: std::mem::take(args),
        },
    })
}
