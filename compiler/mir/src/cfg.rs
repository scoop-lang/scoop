//! Small, iterative SCC traversal shared by call-cycle and loop decisions.

use crate as mir;

pub fn cyclic_nodes(edges: &[Vec<usize>]) -> Vec<bool> {
    let mut reverse = vec![Vec::new(); edges.len()];
    for (from, targets) in edges.iter().enumerate() {
        for &to in targets {
            reverse[to].push(from);
        }
    }
    let mut seen = vec![false; edges.len()];
    let mut order = Vec::new();
    for root in 0..edges.len() {
        if seen[root] {
            continue;
        }
        seen[root] = true;
        let mut stack = vec![(root, 0)];
        while let Some((node, next)) = stack.last_mut() {
            if let Some(&target) = edges[*node].get(*next) {
                *next += 1;
                if !seen[target] {
                    seen[target] = true;
                    stack.push((target, 0));
                }
            } else {
                order.push(*node);
                stack.pop();
            }
        }
    }
    seen.fill(false);
    let mut cyclic = vec![false; edges.len()];
    for root in order.into_iter().rev() {
        if seen[root] {
            continue;
        }
        let mut component = Vec::new();
        let mut pending = vec![root];
        seen[root] = true;
        while let Some(node) = pending.pop() {
            component.push(node);
            for &target in &reverse[node] {
                if !seen[target] {
                    seen[target] = true;
                    pending.push(target);
                }
            }
        }
        if component.len() > 1 || edges[root].contains(&root) {
            for node in component {
                cyclic[node] = true;
            }
        }
    }
    cyclic
}

pub fn block_edges(body: &mir::Body) -> Vec<Vec<usize>> {
    body.blocks
        .iter()
        .map(|(_, block)| {
            let mut targets = Vec::new();
            if let Some(unwind) = block.unwind {
                targets.push(index(unwind));
            }
            targets.extend(terminator_edges(&block.terminator));
            targets
        })
        .collect()
}

pub fn terminator_edges(terminator: &mir::Terminator) -> impl Iterator<Item = usize> {
    terminator.successors().map(index)
}

pub fn index<T>(id: la_arena::Idx<T>) -> usize {
    id.into_raw().into_u32() as usize
}

pub fn defined_local(statement: &mir::Statement) -> Option<mir::LocalId> {
    match statement.kind {
        mir::StatementKind::ValDecl { local, .. }
        | mir::StatementKind::Assign { local, .. }
        | mir::StatementKind::Call(mir::CallEffect::Value {
            destination: local, ..
        }) => Some(local),
        _ => None,
    }
}

/// Locals naming a single dynamic definition throughout one function activation.
pub fn single_definition_locals(
    function: &mir::Function,
    addressed: &std::collections::HashSet<mir::LocalId>,
    cyclic: &[bool],
) -> Vec<bool> {
    let body = &function.body;
    let mut writes = vec![0_u32; body.locals.len()];
    let mut stable = vec![true; body.locals.len()];
    for parameter in &function.params {
        writes[index(parameter.local)] += 1;
    }
    for (id, block) in body.blocks.iter() {
        for statement in &block.statements {
            let Some(local) = defined_local(statement) else {
                continue;
            };
            writes[index(local)] = writes[index(local)].saturating_add(1);
            stable[index(local)] &= !cyclic[index(id)];
        }
    }
    for (local, _) in body.locals.iter() {
        stable[index(local)] &= writes[index(local)] == 1 && !addressed.contains(&local);
    }
    stable
}
