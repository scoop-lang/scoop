//! Choose storage for immutable aggregate snapshots before lowering their definitions.
//! An address-observed binding remains independent even if all its reads are copies.

use super::*;
use mir::cfg::{block_edges, cyclic_nodes, index};

#[derive(Default)]
struct Binding {
    definitions: usize,
    block: Option<mir::BlockId>,
    reads: usize,
    repeated_read: bool,
    copy: Option<mir::LocalId>,
    produced: bool,
}

#[derive(Default)]
pub(super) struct ArgumentSlots {
    stable: HashSet<lir::LocalId>,
    consumed: HashSet<lir::LocalId>,
}

impl ArgumentSlots {
    pub(super) fn stable(&self, local: lir::LocalId) -> bool {
        self.stable.contains(&local)
    }

    pub(super) fn can_pass(&self, local: lir::LocalId, passing: lir::IndirectPassing) -> bool {
        match passing {
            lir::IndirectPassing::ByValue { .. } => self.stable.contains(&local),
            lir::IndirectPassing::CallerCopy { .. } => self.consumed.contains(&local),
        }
    }
}

pub(super) struct Plan {
    aliases: HashMap<mir::LocalId, mir::LocalId>,
    fresh: HashSet<mir::LocalId>,
    consumed: HashSet<mir::LocalId>,
    incoming: HashSet<mir::LocalId>,
    registers: HashSet<mir::LocalId>,
}

impl Plan {
    pub(super) fn new(
        function: &mir::Function,
        signature: &lir::ScoopAbiSignature,
        addressed: &HashSet<mir::LocalId>,
    ) -> Self {
        let mut plan = Self {
            aliases: HashMap::new(),
            fresh: HashSet::new(),
            consumed: HashSet::new(),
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
        for (block_id, block) in function.body.blocks.iter() {
            mir::visit_block_exprs(block, &mut |expr| {
                if let mir::ExprKind::Local(id) = expr.kind
                    && let Some(binding) = bindings.get_mut(&id)
                {
                    binding.reads += 1;
                    binding.repeated_read |= cyclic[index(block_id)];
                }
            });
            for statement in &block.statements {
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
                    binding.block = Some(block_id);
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
        for (id, b) in &bindings {
            if b.definitions == 1 && !cyclic[index(b.block.unwrap())] {
                plan.fresh.insert(*id);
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
        // Count observations after copy coalescing. Reading another alias or
        // repeating the call on a backedge prevents handing a writable slot away.
        let mut observations = HashMap::<mir::LocalId, (usize, bool)>::new();
        for (&id, b) in &bindings {
            let total = observations.entry(plan.root(id)).or_default();
            total.0 += b.reads;
            total.1 |= b.repeated_read;
        }
        for root in plan.aliases.values() {
            observations.get_mut(root).unwrap().0 -= 1;
        }
        for (root, (reads, repeated)) in observations {
            if reads == 1 && !repeated && plan.fresh.contains(&root) {
                plan.consumed.insert(root);
            }
        }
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
                || !bindings[&root].produced
                || function.body.locals[root].ty != function.return_ty
            {
                continue;
            }
            let mut seen = HashSet::new();
            let mut pending = vec![index(bindings[&root].block.unwrap())];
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
        for &id in &self.fresh {
            let LocalSlot::Slot(slot) = local_map[&id] else {
                continue;
            };
            results.insert(slot);
            let root = self.root(id);
            if !self.incoming.contains(&root) {
                args.stable.insert(slot);
                if self.consumed.contains(&root) {
                    args.consumed.insert(slot);
                }
            }
        }
        (results, args)
    }
}
