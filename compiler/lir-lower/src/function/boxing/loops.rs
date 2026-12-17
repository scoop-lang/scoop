//! A loop-invariant box is created on its first executed conversion.

use super::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Eq, Ord, PartialEq, PartialOrd)]
enum Source {
    Zero,
    Bits(u64),
    Local(mir::LocalId),
    Field(Box<Source>, u32),
    Payload(Box<Source>, u32, u32),
    Tag(Box<Source>),
}

impl Source {
    fn read(expr: &mir::Expr) -> Option<Self> {
        Some(match &expr.kind {
            mir::ExprKind::Local(local) => Self::Local(*local),
            mir::ExprKind::IntegerLiteral(value) => Self::Bits(value.raw_bits()),
            mir::ExprKind::FloatLiteral(scoop_identity::FloatConstant::F32(bits)) => {
                Self::Bits(u64::from(*bits))
            }
            mir::ExprKind::FloatLiteral(scoop_identity::FloatConstant::F64(bits)) => {
                Self::Bits(*bits)
            }
            mir::ExprKind::BoolLiteral(value) => Self::Bits(u64::from(*value)),
            mir::ExprKind::CharLiteral(value) => Self::Bits(u64::from(u32::from(*value))),
            mir::ExprKind::FieldAccess { receiver, index }
                if matches!(receiver.ty, mir::Type::Struct(_) | mir::Type::Tuple(_)) =>
            {
                Self::Field(Box::new(Self::read(receiver)?), *index)
            }
            mir::ExprKind::VariantPayloadProject { operand, field } => Self::Payload(
                Box::new(Self::read(operand)?),
                field.variant().variant_index(),
                field.field_index(),
            ),
            mir::ExprKind::EnumField {
                operand,
                variant,
                index,
            } => Self::Payload(Box::new(Self::read(operand)?), *variant, *index),
            mir::ExprKind::EnumTag(operand) => Self::Tag(Box::new(Self::read(operand)?)),
            _ => return None,
        })
    }

    fn stable(&self, locals: &[bool]) -> bool {
        match self {
            Self::Zero | Self::Bits(_) => true,
            Self::Local(id) => locals[mir::cfg::index(*id)],
            Self::Field(base, _) | Self::Payload(base, ..) | Self::Tag(base) => base.stable(locals),
        }
    }

    fn key(expr: &mir::Expr, descriptor: &lir::BoxedValueDescriptor) -> Option<(mir::Type, Self)> {
        let source = match descriptor {
            lir::BoxedValueDescriptor::ZeroSized(_) => Self::Zero,
            lir::BoxedValueDescriptor::NonZero(_) => Self::read(expr)?,
        };
        Some((expr.ty.clone(), source))
    }
}

#[derive(Default)]
pub(in crate::function) struct LoopBoxes(BTreeMap<(mir::Type, Source), lir::LocalId>);

impl LoopBoxes {
    pub(super) fn get(
        &self,
        operand: &mir::Expr,
        descriptor: &lir::BoxedValueDescriptor,
    ) -> Option<lir::LocalId> {
        if self.0.is_empty() {
            return None;
        }
        self.0.get(&Source::key(operand, descriptor)?).copied()
    }
}

impl FunctionLowerer<'_> {
    pub(in crate::function) fn prepare_loop_boxes(
        &mut self,
        function: &mir::Function,
        addressed: &HashSet<mir::LocalId>,
        entry: lir::BlockId,
    ) -> StorageResult<lir::BlockId> {
        let body = &function.body;
        if body.loop_headers.is_empty() {
            return Ok(entry);
        }
        let cyclic = mir::cfg::cyclic_nodes(&mir::cfg::block_edges(body));
        let mut keys = BTreeSet::new();
        for (block, data) in body.blocks.iter() {
            if cyclic[mir::cfg::index(block)] {
                mir::visit_block_exprs(data, &mut |expr| {
                    if let mir::ExprKind::Box(operand) = &expr.kind
                        && let Some(key) = Source::key(
                            operand,
                            &self
                                .target
                                .projection
                                .type_descriptors
                                .for_boxed_type(&operand.ty),
                        )
                    {
                        keys.insert(key);
                    }
                });
            }
        }
        if keys.is_empty() {
            return Ok(entry);
        }
        let stable = mir::cfg::single_definition_locals(function, addressed, &cyclic);
        keys.retain(|(_, source)| source.stable(&stable));
        if keys.is_empty() {
            return Ok(entry);
        }

        // Reuse an existing one-time query prologue. A backedge to the MIR
        // entry must not clear the cache on each iteration.
        let prologue = if entry == self.block_map[&body.entry] {
            let once = self.new_block("box.init");
            self.enter(once);
            self.seal(lir::Terminator::Br(entry));
            once
        } else {
            entry
        };
        for key in keys {
            let slot = self.new_hidden_local(lir::MANAGED_PTR)?;
            self.blocks[prologue]
                .instructions
                .push(lir::Instruction::Store {
                    local: slot,
                    value: lir::Value::NullPointer(lir::PointerKind::Managed),
                });
            self.target.loop_boxes.0.insert(key, slot);
        }
        Ok(prologue)
    }
}
