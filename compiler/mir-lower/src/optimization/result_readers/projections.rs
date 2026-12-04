use super::{mir, snapshots};
use scoop_identity::{ExactTypeKey, NonEmptyVec, PersistentExactTypeId};

pub(super) enum Part {
    Tag(u32),
    Field(u32),
}

impl Part {
    pub(super) fn read(expr: &mir::Expr) -> Option<(mir::LocalId, Self)> {
        let (base, part) = match &expr.kind {
            mir::ExprKind::FieldAccess { receiver, index }
                if matches!(receiver.ty, mir::Type::Struct(_) | mir::Type::Tuple(_)) =>
            {
                (receiver, Self::Field(*index))
            }
            mir::ExprKind::VariantTest { operand, variant } => {
                (operand, Self::Tag(variant.variant_index()))
            }
            mir::ExprKind::VariantPayloadProject { operand, field } => {
                (operand, Self::Field(field.field_index()))
            }
            mir::ExprKind::EnumField { operand, index, .. } => (operand, Self::Field(*index)),
            _ => return None,
        };
        match base.kind {
            mir::ExprKind::Local(id) => Some((id, part)),
            _ => None,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Projection {
    Field(u32, mir::Type),
    Tag,
    TaggedField(u32, mir::Type),
}

impl Projection {
    pub(super) fn candidate(module: &mir::Module, ty: &mir::Type) -> bool {
        match ty {
            mir::Type::Struct(id) => {
                matches!(&module.structs[*id].representation, mir::StructRepresentation::Declared(v) if v.fields.len() >= 3)
            }
            mir::Type::Tuple(fields) => fields.len() >= 3,
            mir::Type::Enum(id, _) => {
                let value = &module.enums[*id];
                value.representation == mir::EnumRepresentation::Algebraic
                    && value.variants.len() == 2
                    && value.variants.iter().any(|v| v.fields.len() >= 2)
            }
            _ => false,
        }
    }

    pub(super) fn new(
        module: &mir::Module,
        ty: &mir::Type,
        field: Option<u32>,
        tag: bool,
    ) -> Option<Self> {
        match ty {
            mir::Type::Enum(id, _) => {
                let Some(i) = field else {
                    return tag.then_some(Self::Tag);
                };
                let variants = &module.enums[*id].variants;
                let ty = &variants[0].fields.get(i as usize)?.ty;
                if variants[1].fields.get(i as usize)?.ty != *ty {
                    return None;
                }
                Some(Self::TaggedField(i, ty.clone()))
            }
            mir::Type::Struct(id) => {
                let mir::StructRepresentation::Declared(s) = &module.structs[*id].representation
                else {
                    return None;
                };
                let i = field?;
                Some(Self::Field(i, s.fields.get(i as usize)?.ty.clone()))
            }
            mir::Type::Tuple(fields) => {
                let i = field?;
                Some(Self::Field(i, fields.get(i as usize)?.clone()))
            }
            _ => None,
        }
    }

    pub(super) fn has_member(&self) -> bool {
        !matches!(self, Self::Tag)
    }

    pub(super) fn covers(&self, requested: &Self) -> bool {
        self == requested || matches!((self, requested), (Self::TaggedField(..), Self::Tag))
    }

    pub(super) fn result_type(&self) -> mir::Type {
        match self {
            Self::Field(_, ty) => ty.clone(),
            Self::Tag => mir::Type::Boolean,
            Self::TaggedField(_, ty) => mir::Type::Tuple(vec![ty.clone(), mir::Type::Boolean]),
        }
    }

    pub(super) fn exact_result(
        &self,
        exact: &mut mir::SourceExactTypeIdentities,
    ) -> Option<PersistentExactTypeId> {
        let result = self.result_type();
        if let Some(entry) = exact.get(&result) {
            return Some(entry.identity_record().id());
        }
        let Self::TaggedField(_, ty) = self else {
            return None;
        };
        let member = exact.get(ty)?.identity_record().id();
        let tag = exact.get(&mir::Type::Boolean)?.identity_record().id();
        let key = ExactTypeKey::Tuple(NonEmptyVec::from_first(member, [tag]));
        let record = mir::SourceExactTypeRecord::from_key(key)
            .expect("a projected result tuple is encodable");
        let id = record.id();
        let entry = mir::SourceExactTypeIdentity::checked(
            result,
            record,
            mir::SourceExactTypeOrigin::Structural,
        )
        .expect("a tuple is structural");
        exact
            .insert_synthesized(entry)
            .expect("a new result tuple has a unique exact type");
        Some(id)
    }

    pub(super) fn read(&self, local: mir::LocalId, part: Part) -> mir::Expr {
        let value = mir::Expr::local(local, self.result_type());
        let value = match (self, &part) {
            (Self::TaggedField(_, ty), Part::Field(_)) => mir::Expr::new(
                ty.clone(),
                mir::ExprKind::FieldAccess {
                    receiver: Box::new(value),
                    index: 0,
                },
            ),
            (Self::TaggedField(..), Part::Tag(_)) => mir::Expr::new(
                mir::Type::Boolean,
                mir::ExprKind::FieldAccess {
                    receiver: Box::new(value),
                    index: 1,
                },
            ),
            _ => value,
        };
        if matches!(part, Part::Tag(1)) {
            mir::Expr::new(
                mir::Type::Boolean,
                mir::ExprKind::Unary {
                    op: mir::UnOp::BoolNot,
                    operand: Box::new(value),
                },
            )
        } else {
            value
        }
    }

    pub(super) fn rewrite_returns(&self, function: &mut mir::Function) -> bool {
        let mut returned = false;
        for (_, block) in function.body.blocks.iter_mut() {
            let mir::Terminator::Return { value } = &mut block.terminator else {
                continue;
            };
            let result = if let Self::Field(index, ty) = self {
                // Ordinary constructors may assign a temporary and return it
                // through a merge. Field splitting handles those definitions.
                mir::Expr::new(
                    ty.clone(),
                    mir::ExprKind::FieldAccess {
                        receiver: Box::new(value.clone()),
                        index: *index,
                    },
                )
            } else {
                let mir::ExprKind::VariantConstruct { fields, variant } = &mut value.kind else {
                    return false;
                };
                let tag = mir::Expr::new(
                    mir::Type::Boolean,
                    mir::ExprKind::BoolLiteral(variant.variant_index() == 0),
                );
                let member = match self {
                    Self::TaggedField(i, _) => Some(*i as usize),
                    _ => None,
                };
                // Calls producing discarded fields occupy their own statements.
                // Retain the original entry for inline operands which can trap
                // or allocate, preserving evaluation and exception order.
                if fields
                    .iter()
                    .enumerate()
                    .any(|(i, f)| Some(i) != member && !snapshots::total(f))
                {
                    return false;
                }
                match member {
                    Some(i) => mir::Expr::new(
                        self.result_type(),
                        mir::ExprKind::TupleLiteral(vec![fields.swap_remove(i), tag]),
                    ),
                    None => tag,
                }
            };
            *value = result.with_debug_origin(value.debug_origin.clone());
            returned = true;
        }
        function.return_ty = self.result_type();
        returned
    }
}
