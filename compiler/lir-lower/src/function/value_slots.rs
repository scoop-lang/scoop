//! Choose storage for immutable aggregate snapshots before lowering their definitions.
//! An address-observed binding remains independent even if all its reads are copies.

use super::*;
use mir::cfg::{block_edges, cyclic_nodes, index};

mod joins;
mod last_uses;
type CallSite = (mir::BlockId, usize);

#[derive(Default)]
struct Binding {
    definitions: usize,
    definition: Option<CallSite>,
    copy: Option<mir::LocalId>,
    produced: bool,
}

#[derive(Default)]
pub(super) struct ArgumentSlots {
    stable: HashSet<lir::LocalId>,
    consumed: HashMap<CallSite, HashSet<lir::LocalId>>,
    pub(super) site: Option<CallSite>,
}

impl ArgumentSlots {
    pub(super) fn stable(&self, local: lir::LocalId) -> bool {
        self.stable.contains(&local)
    }

    pub(super) fn can_pass(&self, local: lir::LocalId, passing: lir::IndirectPassing) -> bool {
        match passing {
            lir::IndirectPassing::ByValue { .. } => self.stable.contains(&local),
            lir::IndirectPassing::CallerCopy { .. } => self
                .site
                .and_then(|site| self.consumed.get(&site))
                .is_some_and(|locals| locals.contains(&local)),
        }
    }
}

pub(super) struct Plan {
    aliases: HashMap<mir::LocalId, mir::LocalId>,
    fresh: HashSet<mir::LocalId>,
    borrowed_results: HashSet<mir::LocalId>,
    consumed: HashMap<CallSite, Vec<mir::LocalId>>,
    incoming: HashSet<mir::LocalId>,
    registers: HashSet<mir::LocalId>,
}

impl Plan {
    pub(super) fn new(
        function: &mir::Function,
        signature: &lir::ScoopAbiSignature,
        addressed: &HashSet<mir::LocalId>,
        needs_place: &HashSet<mir::LocalId>,
    ) -> Self {
        let mut plan = Self {
            aliases: HashMap::new(),
            fresh: HashSet::new(),
            borrowed_results: HashSet::new(),
            consumed: HashMap::new(),
            incoming: HashSet::new(),
            registers: HashSet::new(),
        };
        let mut bindings: HashMap<_, Binding> = function
            .body
            .locals
            .iter()
            .filter(|(_, l)| {
                matches!(
                    l.ty,
                    mir::Type::Struct(_) | mir::Type::Tuple(_) | mir::Type::Enum(..)
                )
            })
            .filter(|(id, _)| !addressed.contains(id))
            .map(|(id, _)| (id, Binding::default()))
            .collect();
        if bindings.is_empty() {
            return plan;
        }
        let edges = block_edges(&function.body);
        let cyclic = cyclic_nodes(&edges);
        for param in &function.params {
            if let Some(binding) = bindings.get_mut(&param.local) {
                binding.definitions += 1;
            }
        }
        for (block_id, block) in function.body.blocks.iter() {
            for (position, statement) in block.statements.iter().enumerate() {
                let (id, init) = match &statement.kind {
                    mir::StatementKind::Call(mir::CallEffect::Value { destination, .. }) => {
                        (*destination, None)
                    }
                    mir::StatementKind::ValDecl { local, init }
                    | mir::StatementKind::Assign { local, value: init } => (*local, Some(init)),
                    _ => continue,
                };
                if let Some(binding) = bindings.get_mut(&id) {
                    binding.definitions += 1;
                    binding.definition = Some((block_id, position));
                    if let Some(mir::ExprKind::Local(source)) = init.map(|e| &e.kind) {
                        binding.copy = Some(*source);
                    }
                    binding.produced = init.is_none_or(|e| {
                        matches!(
                            e.kind,
                            mir::ExprKind::StructConstruct { .. }
                                | mir::ExprKind::StructInit { .. }
                                | mir::ExprKind::TupleLiteral(_)
                                | mir::ExprKind::VariantConstruct { .. }
                        )
                    });
                }
            }
        }
        let iteration_locals = iteration_locals(&function.body, &bindings, &cyclic);
        for (id, b) in &bindings {
            if b.definitions == 1
                && b.definition.is_some_and(|(block, _)| {
                    !cyclic[index(block)] || iteration_locals.contains_key(id)
                })
            {
                plan.fresh.insert(*id);
            }
        }
        // This private slot has no writable aliases and no other definition.
        // A call can fill it directly even if its readers are in other loop
        // blocks, provided neither the call nor its unwind path can see the old value.
        for local in needs_place.difference(addressed) {
            let Some(binding) = bindings.get(local) else {
                continue;
            };
            let Some((block, position)) = binding.definition else {
                continue;
            };
            let block = &function.body.blocks[block];
            let statement = &block.statements[position];
            if binding.definitions != 1
                || plan.fresh.contains(local)
                || block.unwind.is_some()
                || !matches!(
                    statement.kind,
                    mir::StatementKind::Call(mir::CallEffect::Value { .. })
                )
            {
                continue;
            }
            let mut reads_old = false;
            mir::visit_statement_exprs(statement, &mut |expr| {
                reads_old |= snapshot_read(expr) == Some(*local)
            });
            if !reads_old {
                plan.borrowed_results.insert(*local);
            }
        }
        for &id in bindings.keys() {
            if !plan.fresh.contains(&id) {
                continue;
            }
            let mut root = id;
            let mut path = HashSet::new();
            while let Some(previous) = bindings[&root].copy {
                if !path.insert(root) {
                    root = id;
                    break;
                }
                if !plan.fresh.contains(&previous)
                    || function.body.locals[previous].ty != function.body.locals[id].ty
                {
                    break;
                }
                root = previous;
            }
            if root != id {
                plan.aliases.insert(id, root);
            }
        }
        joins::coalesce(
            &mut plan,
            &function.body,
            &bindings,
            needs_place,
            &edges,
            &cyclic,
        );
        plan.consumed =
            last_uses::analyze(&plan, &function.body, &edges, &cyclic, &iteration_locals);
        let required_roots: HashSet<_> =
            needs_place.iter().map(|&local| plan.root(local)).collect();
        let indirect = match signature.result() {
            lir::AbiReturn::Indirect(result) if !result.scan().contains_reference() => true,
            lir::AbiReturn::Direct(lir::AbiDirectValue::DirectParts(parts))
                if !parts.value().scan().contains_reference() =>
            {
                false
            }
            _ => return plan,
        };
        // All normal exits reachable after this initialization must commit the
        // same snapshot. Include exceptional successors and finally overrides.
        let returns: Vec<_> = function
            .body
            .blocks
            .iter()
            .map(|(_, block)| match &block.terminator {
                mir::Terminator::Return { value } => Some(match value.kind {
                    mir::ExprKind::Local(id) => Some(plan.root(id)),
                    _ => None,
                }),
                _ => None,
            })
            .collect();
        let candidates: HashSet<_> = returns.iter().flatten().flatten().copied().collect();
        for root in candidates {
            if !plan.fresh.contains(&root)
                || required_roots.contains(&root)
                || iteration_locals.contains_key(&root)
                || !bindings[&root].produced
                || function.body.locals[root].ty != function.return_ty
            {
                continue;
            }
            let mut seen = HashSet::new();
            let mut pending = vec![index(bindings[&root].definition.unwrap().0)];
            let mut eligible = true;
            while let Some(block) = pending.pop() {
                if !seen.insert(block) {
                    continue;
                }
                if returns[block].is_some_and(|returned| returned != Some(root)) {
                    eligible = false;
                    break;
                }
                pending.extend(&edges[block]);
            }
            if eligible {
                if indirect {
                    plan.incoming.insert(root);
                } else {
                    plan.registers.insert(root);
                }
            }
        }
        plan
    }

    pub(super) fn root(&self, id: mir::LocalId) -> mir::LocalId {
        self.aliases.get(&id).copied().unwrap_or(id)
    }

    pub(super) fn in_register(&self, id: mir::LocalId) -> bool {
        self.registers.contains(&id)
    }

    pub(super) fn is_incoming(&self, id: mir::LocalId) -> bool {
        self.incoming.contains(&id)
    }

    pub(super) fn lower(
        &self,
        local_map: &HashMap<mir::LocalId, LocalSlot>,
    ) -> (HashSet<lir::LocalId>, ArgumentSlots) {
        let mut results = HashSet::new();
        let mut args = ArgumentSlots::default();
        for id in &self.borrowed_results {
            if let LocalSlot::Slot(slot) = local_map[id] {
                results.insert(slot);
            }
        }
        for &id in &self.fresh {
            let LocalSlot::Slot(slot) = local_map[&id] else {
                continue;
            };
            results.insert(slot);
            let root = self.root(id);
            if !self.incoming.contains(&root) {
                args.stable.insert(slot);
            }
        }
        for (site, roots) in &self.consumed {
            for root in roots {
                if let LocalSlot::Slot(slot) = local_map[root]
                    && args.stable.contains(&slot)
                {
                    args.consumed.entry(*site).or_default().insert(slot);
                }
            }
        }
        (results, args)
    }
}

/// A loop-local slot can be reused at the next definition if every observation
/// follows that definition in the same block, including uses on exceptional paths.
fn iteration_locals(
    body: &mir::Body,
    bindings: &HashMap<mir::LocalId, Binding>,
    cyclic: &[bool],
) -> HashMap<mir::LocalId, CallSite> {
    let mut locals: HashMap<_, _> = bindings
        .iter()
        .filter_map(|(&id, b)| {
            let site = b.definition?;
            (b.definitions == 1 && cyclic[index(site.0)]).then_some((id, site))
        })
        .collect();
    if locals.is_empty() {
        return locals;
    }
    for (block_id, block) in body.blocks.iter() {
        let mut observe = |expr: &mir::Expr, position| {
            if let Some(id) = snapshot_read(expr)
                && locals
                    .get(&id)
                    .is_some_and(|&(owner, def)| owner != block_id || position <= def)
            {
                locals.remove(&id);
            }
        };
        for (position, stmt) in block.statements.iter().enumerate() {
            mir::visit_statement_exprs(stmt, &mut |expr| observe(expr, position));
        }
        mir::visit_terminator_exprs(&block.terminator, &mut |expr| {
            observe(expr, block.statements.len())
        });
    }
    locals
}

fn snapshot_read(expr: &mir::Expr) -> Option<mir::LocalId> {
    match expr.kind {
        mir::ExprKind::Local(id)
        | mir::ExprKind::AddressOf {
            local: id,
            purpose: mir::LocalAddressUse::ReadOnlyArgument,
            ..
        } => Some(id),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
