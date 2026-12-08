//! Reuse allocation proofs when one remaining receiver call blocks replacement.

use std::collections::HashSet;

use super::{index, mir, origins::AllocationKind, uses::Plan};

pub(in crate::optimization) struct InlineReceivers(Plan);

pub(in crate::optimization) struct Receiver {
    pub class: mir::ClassId,
    pub allocation: (mir::BlockId, usize),
    pub aliases: HashSet<mir::LocalId>,
}

impl InlineReceivers {
    pub fn new(module: &mir::Module, function: &mir::Function) -> Option<Self> {
        super::has_candidate(function).then(|| Self(Plan::new(module, function, false)))
    }

    pub fn closure_allocation(&self, operand: &mir::Expr, class: mir::ClosureClassId) -> bool {
        let Some(local) = super::local_alias(operand) else {
            return false;
        };
        self.0.sources.locals[index(local)]
            .unique()
            .is_some_and(|id| {
                self.0.single_use[index(id)]
                    && matches!(&self.0.sources.allocations[id].kind,
                AllocationKind::Closure { class: actual, .. } if *actual == class)
            })
    }

    pub fn initialized_fields(
        &self,
        module: &mir::Module,
        function: &mir::Function,
        operand: &mir::Expr,
        fields: &[u32],
        block: mir::BlockId,
        statement: usize,
    ) -> bool {
        self.0.initialized_fields(
            module,
            function,
            operand,
            fields,
            super::origins::Site { block, statement },
        )
    }

    fn single_class(
        &self,
        operand: &mir::Expr,
    ) -> Option<(super::origins::AllocationId, mir::ClassId)> {
        let candidate = self.0.sources.locals[index(super::local_alias(operand)?)].unique()?;
        if !self.0.single_use[index(candidate)] {
            return None;
        }
        let allocation = &self.0.sources.allocations[candidate];
        let AllocationKind::Class(class) = allocation.kind else {
            return None;
        };
        Some((candidate, class))
    }

    pub fn fresh_class(&self, operand: &mir::Expr) -> Option<mir::ClassId> {
        self.single_class(operand).map(|(_, class)| class)
    }

    /// A materialized callee may publish or mutate the object. All aliases of
    /// this dynamic instance must already be dead in both caller continuations.
    pub fn consumed_at(
        &self,
        function: &mir::Function,
        operand: &mir::Expr,
        block: mir::BlockId,
        statement: usize,
    ) -> bool {
        let Some(receiver) = self.receiver(operand) else {
            return false;
        };
        let mentions = |expr: &mir::Expr| match expr.kind {
            mir::ExprKind::Local(local) | mir::ExprKind::AddressOf { local, .. } => {
                receiver.aliases.contains(&local)
            }
            _ => false,
        };
        let mut visited = vec![false; function.body.blocks.len()];
        let mut pending = vec![(block, statement + 1)];
        while let Some((id, start)) = pending.pop() {
            if start == 0 && std::mem::replace(&mut visited[index(id)], true) {
                continue;
            }
            let block = &function.body.blocks[id];
            let fresh = id == receiver.allocation.0 && start <= receiver.allocation.1;
            let end = if fresh {
                receiver.allocation.1
            } else {
                block.statements.len()
            };
            let mut observed = false;
            for stmt in &block.statements[start..end] {
                mir::visit_statement_exprs(stmt, &mut |e| observed |= mentions(e));
            }
            if !fresh {
                mir::visit_terminator_exprs(&block.terminator, &mut |e| observed |= mentions(e));
                pending.extend(block.terminator.successors().map(|id| (id, 0)));
            }
            if observed {
                return false;
            }
            // The selected call itself and any earlier statement in the
            // allocation's block may transfer to its exceptional successor.
            if start != 0 || !fresh || start < end {
                pending.extend(block.unwind.map(|id| (id, 0)));
            }
        }
        true
    }

    pub fn receiver(&self, operand: &mir::Expr) -> Option<Receiver> {
        let (candidate, class) = self.single_class(operand)?;
        let allocation = &self.0.sources.allocations[candidate];
        Some(Receiver {
            class,
            allocation: (allocation.site.block, allocation.site.statement),
            aliases: self
                .0
                .sources
                .locals
                .iter()
                .enumerate()
                .filter(|(_, origins)| origins.unique() == Some(candidate))
                .map(|(id, _)| mir::LocalId::from_raw(la_arena::RawIdx::from_u32(id as u32)))
                .collect(),
        })
    }
}
