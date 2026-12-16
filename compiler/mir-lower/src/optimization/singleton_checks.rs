//! An ensure that returns normally has published this singleton permanently.
//! Keep the actual root reads in MIR: a moving collection may update them.

use super::{graph::index, mir};
use std::collections::{HashSet, VecDeque};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Ensure {
    Local(mir::FunctionId),
    External(mir::ExternalCallableUseId),
}

pub(super) fn run(module: &mut mir::Module, selected: &mir::SelectedExternalMirSet) {
    let mut ensures: HashSet<_> = module
        .initialization_units
        .iter()
        .filter(|(_, unit)| matches!(unit.kind, mir::InitializationUnitKind::LazySingleton { .. }))
        .map(|(_, unit)| Ensure::Local(unit.ensure))
        .collect();
    let imported: HashSet<_> = selected
        .objects()
        .iter()
        .filter_map(|object| selected.callable_for(object.provider(), object.ensure()))
        .collect();
    ensures.extend(
        module
            .meta
            .external_callables
            .iter()
            .filter_map(|(id, usage)| {
                imported
                    .contains(&usage.reference())
                    .then_some(Ensure::External(id))
            }),
    );
    if ensures.is_empty() {
        return;
    }
    for (_, function) in module.functions.iter_mut() {
        eliminate(&mut function.body, &ensures);
    }
}

fn check(statement: &mir::Statement, ensures: &HashSet<Ensure>) -> Option<Ensure> {
    let mir::StatementKind::Call(mir::CallEffect::Unit(mir::Call {
        target: mir::CallTarget::Direct(callee),
        args,
        ..
    })) = &statement.kind
    else {
        return None;
    };
    let key = match callee {
        mir::Callee::User(id) => Ensure::Local(*id),
        mir::Callee::External(id) => Ensure::External(*id),
        _ => return None,
    };
    (args.is_empty() && ensures.contains(&key)).then_some(key)
}

fn eliminate(body: &mut mir::Body, ensures: &HashSet<Ensure>) {
    let mut seen = HashSet::new();
    if !body
        .blocks
        .iter()
        .flat_map(|(_, b)| &b.statements)
        .filter_map(|s| check(s, ensures))
        .any(|key| !seen.insert(key))
    {
        return;
    }
    let mut incoming = vec![None; body.blocks.len()];
    incoming[index(body.entry)] = Some(HashSet::new());
    let mut pending = VecDeque::from([body.entry]);
    while let Some(id) = pending.pop_front() {
        let block = &body.blocks[id];
        let mut ready = incoming[index(id)]
            .as_ref()
            .expect("reachable block")
            .clone();
        let mut merge = |target, facts: &HashSet<Ensure>| {
            let slot = &mut incoming[index(target)];
            if let Some(previous) = slot {
                let size = previous.len();
                previous.retain(|key| facts.contains(key));
                if previous.len() == size {
                    return;
                }
            } else {
                *slot = Some(facts.clone());
            }
            pending.push_back(target);
        };
        // Any call in the block, including the first ensure, can unwind.
        if let Some(handler) = block.unwind {
            merge(handler, &ready);
        }
        ready.extend(block.statements.iter().filter_map(|s| check(s, ensures)));
        for successor in block.terminator.successors() {
            merge(successor, &ready);
        }
    }
    for (id, block) in body.blocks.iter_mut() {
        if let Some(ready) = &mut incoming[index(id)] {
            block
                .statements
                .retain(|s| check(s, ensures).is_none_or(|key| ready.insert(key)));
        }
    }
}

#[cfg(test)]
mod tests;
