//! Forward branch-local call results directly into their common stack slot.

use super::*;

pub(super) fn coalesce(
    plan: &mut Plan,
    body: &mir::Body,
    bindings: &HashMap<mir::LocalId, Binding>,
    needs_place: &HashSet<mir::LocalId>,
    edges: &[Vec<usize>],
    cyclic: &[bool],
) {
    if !bindings.values().any(|b| b.definitions > 1) {
        return;
    }
    let mut candidates = HashMap::<_, Vec<_>>::new();
    let mut handlers = Vec::new();
    for (block_id, block) in body.blocks.iter() {
        if cyclic[index(block_id)] {
            continue;
        }
        for pair in block.statements.windows(2) {
            let mir::StatementKind::Call(mir::CallEffect::Value {
                destination: source,
                ..
            }) = pair[0].kind
            else {
                continue;
            };
            let mir::StatementKind::Assign { local, ref value } = pair[1].kind else {
                continue;
            };
            if !matches!(value.kind, mir::ExprKind::Local(id) if id == source)
                || !plan.fresh.contains(&source)
                || needs_place.contains(&source)
                || needs_place.contains(&local)
                || !bindings.get(&local).is_some_and(|b| b.definitions > 1)
                || body.locals[source].ty != body.locals[local].ty
            {
                continue;
            }
            let mut reads_old = false;
            mir::visit_statement_exprs(&pair[0], &mut |expr| {
                reads_old |= snapshot_read(expr) == Some(local);
            });
            if !reads_old {
                candidates.entry(local).or_default().push(source);
                handlers.extend(block.unwind.map(index));
            }
        }
    }
    if candidates.is_empty() {
        return;
    }
    // A throwing callee may already have written its indirect result.
    let mut exceptional = vec![false; edges.len()];
    while let Some(block) = handlers.pop() {
        if !exceptional[block] {
            exceptional[block] = true;
            handlers.extend(&edges[block]);
        }
    }
    let mut reads = vec![0usize; body.locals.len()];
    for (block_id, block) in body.blocks.iter() {
        mir::visit_block_exprs(block, &mut |expr| {
            if let Some(id) = snapshot_read(expr) {
                reads[index(id)] += 1;
                if exceptional[index(block_id)] {
                    candidates.remove(&id);
                }
            }
        });
    }
    for (local, sources) in candidates {
        // Account for every definition (including parameters). Only the calls
        // above may fill this slot. It is still mutable for argument passing.
        if bindings[&local].definitions != sources.len()
            || !sources.iter().all(|&source| reads[index(source)] == 1)
        {
            continue;
        }
        for source in sources {
            plan.fresh.remove(&source);
            plan.aliases.insert(source, local);
        }
        plan.borrowed_results.insert(local);
    }
}
