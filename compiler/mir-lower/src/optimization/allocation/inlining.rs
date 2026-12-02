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
