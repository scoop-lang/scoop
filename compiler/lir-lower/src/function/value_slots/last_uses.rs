//! Locate calls that can take over a private source slot after its last observation.

use super::*;

pub(super) fn analyze(
    plan: &Plan,
    body: &mir::Body,
    edges: &[Vec<usize>],
    cyclic: &[bool],
    iteration_locals: &HashMap<mir::LocalId, CallSite>,
) -> HashMap<CallSite, Vec<mir::LocalId>> {
    // Keep only the last read in each block. A repeated argument, or a read
    // in an indirect target or another operand, still observes the same slot.
    let mut observations = HashMap::<mir::LocalId, HashMap<mir::BlockId, Option<usize>>>::new();
    for (block_id, block) in body.blocks.iter() {
        for (position, statement) in block.statements.iter().enumerate() {
            match &statement.kind {
                mir::StatementKind::ValDecl { local, init }
                | mir::StatementKind::Assign { local, value: init }
                    if matches!(init.kind, mir::ExprKind::Local(source) if plan.root(*local) == plan.root(source)) =>
                {
                    continue; // The copy coalesces into its source.
                }
                _ => {}
            }
            let mut reads = HashMap::<mir::LocalId, usize>::new();
            mir::visit_statement_exprs(statement, &mut |expr| {
                if let mir::ExprKind::Local(id) = expr.kind {
                    let root = plan.root(id);
                    if plan.fresh.contains(&root) {
                        *reads.entry(root).or_default() += 1;
                    }
                }
            });
            let call = match &statement.kind {
                mir::StatementKind::Call(
                    mir::CallEffect::Unit(call) | mir::CallEffect::Value { call, .. },
                ) => Some(call),
                _ => None,
            };
            for (root, count) in reads {
                let passed_once = count == 1
                    && call.is_some_and(|call| {
                        call.args.iter().any(|arg| {
                    matches!(arg.kind, mir::ExprKind::Local(id) if plan.root(id) == root)
                })
                    });
                observations
                    .entry(root)
                    .or_default()
                    .insert(block_id, passed_once.then_some(position));
            }
        }
        mir::visit_terminator_exprs(&block.terminator, &mut |expr| {
            if let mir::ExprKind::Local(id) = expr.kind {
                let root = plan.root(id);
                if plan.fresh.contains(&root) {
                    observations.entry(root).or_default().insert(block_id, None);
                }
            }
        });
    }
    let mut predecessors = vec![Vec::new(); edges.len()];
    for (from, targets) in edges.iter().enumerate() {
        for &to in targets {
            predecessors[to].push(from);
        }
    }
    let mut result = HashMap::<CallSite, Vec<mir::LocalId>>::new();
    for (root, reads) in observations {
        if !reads.values().any(Option::is_some) {
            continue;
        }
        let mut used_later = HashSet::new();
        if reads.len() > 1 {
            let mut pending: Vec<_> = reads
                .keys()
                .flat_map(|block| predecessors[index(*block)].iter().copied())
                .collect();
            while let Some(block) = pending.pop() {
                if used_later.insert(block) {
                    pending.extend(&predecessors[block]);
                }
            }
        }
        for (block, last) in reads {
            if let Some(position) = last
                && (!cyclic[index(block)] || iteration_locals.contains_key(&root))
                && !used_later.contains(&index(block))
            {
                result.entry((block, position)).or_default().push(root);
            }
        }
    }
    result
}
