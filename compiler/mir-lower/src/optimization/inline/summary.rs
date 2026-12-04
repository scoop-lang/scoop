//! Reusable facts about a stable template; no call-site decisions are cached.

use std::collections::{HashMap, HashSet};

use super::{Context, Target, exception_paths, flow, mir, policy, simplify};

pub(super) struct Summary {
    pub original: policy::Cost,
    pub baseline: policy::Cost,
    pub blocks: Vec<(mir::BlockId, mir::BasicBlock)>,
    pub parameter_copies: usize,
    pub return_copy: usize,
    pub indirect_calls: bool,
    pub array_access: bool,
    parameters_read: Vec<bool>,
    block_sizes: HashMap<mir::BlockId, usize>,
    cold: HashSet<mir::BlockId>,
    variable_divisions: HashSet<mir::BlockId>,
}

impl Summary {
    pub fn new(
        module: &mir::Module,
        function: &mir::Function,
        effects: &exception_paths::Effects<'_>,
        types: flow::ModuleTypes,
    ) -> Self {
        let blocks = simplify::blocks(module, function, &[], types);
        let blocks = effects.resolve_calls(function, &[], blocks);
        Self::from_blocks(&module.structs, function, blocks)
    }

    pub fn from_blocks(
        structs: &la_arena::Arena<mir::StructDef>,
        function: &mir::Function,
        blocks: Vec<(mir::BlockId, mir::BasicBlock)>,
    ) -> Self {
        let mut reads = HashSet::new();
        let mut indirect_calls = false;
        let mut array_access = false;
        let mut variable_divisions = HashSet::new();
        for (id, block) in &blocks {
            for statement in &block.statements {
                if let mir::StatementKind::Call(effect) = &statement.kind {
                    indirect_calls |= !matches!(
                        crate::optimization::call(effect).target,
                        mir::CallTarget::Direct(_)
                    );
                }
                array_access |= matches!(statement.kind, mir::StatementKind::ArraySet { .. });
            }
            mir::visit_block_exprs(block, &mut |expr| {
                if divisor_is_constant(expr) == Some(false) {
                    variable_divisions.insert(*id);
                }
                if let mir::ExprKind::Local(local) | mir::ExprKind::AddressOf { local, .. } =
                    expr.kind
                {
                    reads.insert(local);
                }
                array_access |= matches!(expr.kind, mir::ExprKind::ArrayGet { .. });
            });
        }
        let refs = blocks
            .iter()
            .map(|(id, block)| (*id, block))
            .collect::<Vec<_>>();
        let baseline =
            policy::blocks_cost(structs, refs.iter().copied()).with_parameters(structs, function);
        Self {
            variable_divisions,
            original: policy::function_cost(structs, function),
            baseline,
            cold: policy::cold_blocks(&refs),
            block_sizes: refs
                .iter()
                .map(|(id, block)| (*id, policy::block_cost(structs, block)))
                .collect(),
            blocks,
            parameter_copies: function
                .params
                .iter()
                .map(|p| policy::copy_cost(structs, &p.ty))
                .sum(),
            return_copy: policy::copy_cost(structs, &function.return_ty),
            parameters_read: function
                .params
                .iter()
                .map(|p| reads.contains(&p.local))
                .collect(),
            indirect_calls,
            array_access,
        }
    }

    pub fn argument_sensitive(&self, arguments: &[flow::ValueFacts]) -> bool {
        self.parameters_read
            .iter()
            .zip(arguments)
            .any(|(&read, facts)| {
                read && (facts.constant.is_some() || facts.actual != flow::ActualType::Unknown)
            })
    }

    pub fn savings(
        &self,
        structs: &la_arena::Arena<mir::StructDef>,
        blocks: &[(mir::BlockId, mir::BasicBlock)],
    ) -> usize {
        // An untaken branch contributes no executed work. Only surviving
        // blocks may earn a simplification credit; all blocks affect size.
        let mut cheaper_division = false;
        let local_savings: usize = blocks
            .iter()
            .map(|(id, block)| {
                let saved = self
                    .block_sizes
                    .get(id)
                    .copied()
                    .unwrap_or(0)
                    .saturating_sub(policy::block_cost(structs, block));
                if self.cold.contains(id) {
                    saved / 4
                } else {
                    if !cheaper_division && self.variable_divisions.contains(id) {
                        let mut constant = false;
                        let mut dynamic = false;
                        mir::visit_block_exprs(
                            block,
                            &mut |expr| match divisor_is_constant(expr) {
                                Some(true) => constant = true,
                                Some(false) => dynamic = true,
                                None => {}
                            },
                        );
                        cheaper_division = constant && !dynamic;
                    }
                    saved
                }
            })
            .sum();
        // Quotient and remainder may share the same machine divide.
        local_savings + usize::from(cheaper_division) * policy::DIRECT_CALL
    }
}

fn divisor_is_constant(expr: &mir::Expr) -> Option<bool> {
    let mir::ExprKind::SafeIntegerDivRem { rhs, .. } = &expr.kind else {
        return None;
    };
    match rhs.kind {
        mir::ExprKind::IntegerLiteral(value) => (value.raw_bits() != 0).then_some(true),
        _ => Some(false),
    }
}

pub(super) fn complexity(blocks: &[(mir::BlockId, mir::BasicBlock)]) -> usize {
    blocks
        .iter()
        .map(|(_, block)| {
            usize::from(matches!(block.terminator, mir::Terminator::Branch { .. }))
                + 2 * usize::from(block.unwind.is_some())
        })
        .sum()
}

impl Context<'_, '_> {
    pub(super) fn specialized_blocks(
        &self,
        target: Target,
        arguments: &[flow::ValueFacts],
        effects: &mut exception_paths::Effects<'_>,
    ) -> Vec<(mir::BlockId, mir::BasicBlock)> {
        let source = self.template(target);
        let facts = self.summary(target, effects);
        let mut blocks = if facts.argument_sensitive(arguments) {
            let blocks = simplify::blocks(self.module, source, arguments, self.types);
            if facts.indirect_calls {
                effects.resolve_calls(source, arguments, blocks)
            } else {
                blocks
            }
        } else {
            facts.blocks.clone()
        };
        if self.ordinary
            && self.exceptional.contains(&target)
            && !policy::supported_blocks(blocks.iter().map(|(_, b)| b))
            && let Some(specialized) = effects.specialize(source, arguments, blocks.clone())
        {
            blocks = specialized;
        }
        blocks
    }
}
