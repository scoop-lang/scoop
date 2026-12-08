//! Attribute a removable loop dispatch to the call that produces its receiver.

use std::collections::HashMap;

use super::{Context, flow, index, mir, policy};
use crate::optimization::allocation::{defined_local, local_alias, statement_alias};
use crate::optimization::{call, dispatch};
use mir::optimization_report::InlineHeat;

#[derive(Clone, Copy, Default)]
enum Definition {
    #[default]
    Unknown,
    Alias(mir::LocalId),
    Call,
    Other,
}

pub(super) struct ReceiverUses<'a> {
    uses: HashMap<mir::LocalId, Vec<(InlineHeat, &'a mir::CallEffect)>>,
}

impl<'a> ReceiverUses<'a> {
    pub fn new(function: &'a mir::Function, heats: &[InlineHeat]) -> Self {
        let mut definitions = vec![Definition::Unknown; function.body.locals.len()];
        let mut receivers = Vec::new();
        for param in &function.params {
            definitions[index(param.local)] = Definition::Other;
        }
        for (id, block) in function.body.blocks.iter() {
            let heat = heats[index(id)];
            for statement in &block.statements {
                if let Some(local) = defined_local(statement) {
                    let def = &mut definitions[index(local)];
                    *def = if !matches!(def, Definition::Unknown) {
                        Definition::Other
                    } else if matches!(statement.kind, mir::StatementKind::Call(_)) {
                        Definition::Call
                    } else {
                        statement_alias(statement).map_or(Definition::Other, Definition::Alias)
                    };
                }
                if heat.loop_depth > 0
                    && heat.numerator > heat.denominator
                    && let mir::StatementKind::Call(effect) = &statement.kind
                    && let Some(receiver) = call(effect).target.receiver().and_then(local_alias)
                {
                    receivers.push((receiver, heat, effect));
                }
            }
            mir::visit_block_exprs(block, &mut |expr| {
                if let mir::ExprKind::AddressOf { local, .. } = expr.kind {
                    definitions[index(local)] = Definition::Other;
                }
            });
        }
        let mut uses = HashMap::<_, Vec<_>>::new();
        for (mut receiver, heat, effect) in receivers {
            // A cycle of copies has no unique producer.
            for _ in 0..definitions.len() {
                match definitions[index(receiver)] {
                    Definition::Alias(source) => receiver = source,
                    Definition::Call => {
                        uses.entry(receiver).or_default().push((heat, effect));
                        break;
                    }
                    Definition::Other | Definition::Unknown => break,
                }
            }
        }
        Self { uses }
    }

    pub fn savings(
        &self,
        context: &Context<'_, '_>,
        caller: &mir::Function,
        result: mir::LocalId,
        heat: InlineHeat,
        callee: &mir::Function,
        arguments: &[flow::ValueFacts],
    ) -> Option<usize> {
        let uses = self.uses.get(&result)?;
        let mut hotter = uses
            .iter()
            .filter(|(use_heat, _)| use_heat.loop_depth > heat.loop_depth)
            .peekable();
        hotter.peek()?;
        let actual = flow::Analysis::new(context.module, callee, context.types)
            .with_arguments(arguments)
            .returned_actual()?;
        hotter
            .filter_map(|(use_heat, effect)| {
                let result_ty = match effect {
                    mir::CallEffect::Unit(_) => &mir::Type::Unit,
                    mir::CallEffect::Value { destination, .. } => {
                        &caller.body.locals[*destination].ty
                    }
                };
                dispatch::resolve(
                    context.module,
                    context.selected,
                    context.dispatch,
                    call(effect),
                    result_ty,
                    actual,
                )?;
                Some(
                    ((policy::INDIRECT_CALL - policy::DIRECT_CALL) as u128
                        * u128::from(use_heat.numerator)
                        * u128::from(heat.denominator)
                        / (u128::from(use_heat.denominator) * u128::from(heat.numerator)))
                    .min(usize::MAX as u128) as usize,
                )
            })
            .max()
    }
}
