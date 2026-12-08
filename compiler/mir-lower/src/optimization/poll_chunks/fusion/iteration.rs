use std::collections::BTreeSet;

use super::super::{
    checks,
    header::Header,
    mir, recognize,
    values::{self, Length},
};

pub(super) struct Iteration {
    pub header: mir::BlockId,
    pub inner: mir::BlockId,
    pub preheader: mir::BlockId,
    pub exit: mir::BlockId,
    pub index: mir::LocalId,
    pub array: Length,
    pub element: mir::Type,
    pub statements: Vec<mir::Statement>,
    pub reads: BTreeSet<mir::LocalId>,
    pub writes: BTreeSet<mir::LocalId>,
    pub store: Option<usize>,
    pub loads: bool,
}

impl Iteration {
    pub fn read(
        module: &mir::Module,
        function: &mir::Function,
        header: mir::BlockId,
        head: &Header,
        incoming: &[Vec<mir::BlockId>],
        chunk: u32,
    ) -> Option<Self> {
        if head.chain != [header] || head.start != Some(0) || !head.ascending {
            return None;
        }
        let original = recognize::shape(function, header, head, incoming)?;
        if original.step != 1 || !original.index_snapshots.is_empty() {
            return None;
        }
        let projected = original
            .body
            .blocks
            .iter()
            .any(|&b| !matches!(function.body.blocks[b].terminator, mir::Terminator::Goto(_)));
        let (projection, guards);
        let body = if projected {
            projection = checks::project(module, function, header, head, &original, chunk)?;
            guards = projection.guards;
            &projection.body
        } else {
            guards = Vec::new();
            &function.body
        };
        let mut current = head.inner;
        let mut statements = Vec::new();
        let mut reads = BTreeSet::new();
        let mut writes = BTreeSet::new();
        let mut array = None;
        let mut store = None;
        let mut loads = false;
        // The iteration region has only one back edge. A remaining branch or
        // side exit means evaluation order cannot be changed here.
        let region: BTreeSet<_> = original.body.blocks.into_iter().collect();
        while current != header {
            if !region.contains(&current) {
                return None;
            }
            let block = &body.blocks[current];
            let mir::Terminator::Goto(next) = block.terminator else {
                return None;
            };
            for statement in &block.statements {
                if matches!(&statement.kind, mir::StatementKind::Expr(e) if matches!(e.kind, mir::ExprKind::UnitLiteral))
                {
                    continue;
                }
                let mut valid = true;
                let mut loaded = false;
                let mut access = |receiver: &mir::Expr, subscript: &mir::Expr, ty: &mir::Type| {
                    let candidate = (head.invariants.array(receiver)?, ty.clone());
                    if !matches!(subscript.kind, mir::ExprKind::Local(i) if i == head.index)
                        || array.as_ref().is_some_and(|old| old != &candidate)
                    {
                        return None;
                    }
                    array = Some(candidate);
                    Some(())
                };
                mir::visit_statement_exprs(statement, &mut |e| {
                    valid &= match &e.kind {
                        mir::ExprKind::Local(local) => {
                            reads.insert(*local);
                            true
                        }
                        mir::ExprKind::ArrayGet { array, index, .. } => {
                            loaded = true;
                            store.is_none() && access(array, index, &e.ty).is_some()
                        }
                        mir::ExprKind::ArrayLen { operand, .. } => {
                            head.invariants.array(operand).is_some()
                        }
                        mir::ExprKind::FieldAccess { receiver, .. } => record(module, &receiver.ty),
                        mir::ExprKind::StructInit { .. }
                        | mir::ExprKind::StructConstruct { .. } => record(module, &e.ty),
                        mir::ExprKind::IntegerLiteral(_)
                        | mir::ExprKind::BoolLiteral(_)
                        | mir::ExprKind::FloatLiteral(_)
                        | mir::ExprKind::IntegerBinary { .. }
                        | mir::ExprKind::IntegerUnary { .. }
                        | mir::ExprKind::IntegerCompare { .. }
                        | mir::ExprKind::IntegerCompareTo { .. }
                        | mir::ExprKind::IntegerConversion { .. }
                        | mir::ExprKind::IntegerShift { .. }
                        | mir::ExprKind::FloatUnary { .. }
                        | mir::ExprKind::FloatBinary { .. }
                        | mir::ExprKind::FloatConversion { .. }
                        | mir::ExprKind::Unary { .. } => true,
                        _ => false,
                    };
                });
                if !valid {
                    return None;
                }
                loads |= loaded;
                if let Some((destination, _)) = values::definition(statement) {
                    writes.insert(destination);
                } else if let mir::StatementKind::ArraySet {
                    array,
                    index,
                    value,
                    field: None,
                    ..
                } = &statement.kind
                {
                    access(array, index, &value.ty)?;
                    if store.replace(statements.len()).is_some() {
                        return None;
                    }
                } else {
                    return None;
                }
                statements.push(statement.clone());
            }
            current = next;
        }
        let (array, element) = array?;
        if values::defined_local(statements.last()?) != Some(head.index)
            || !record(module, &element)
            || guards
                .iter()
                .any(|g| matches!(g, checks::facts::Guard::Length(other) if *other != array))
        {
            return None;
        }
        Some(Self {
            header,
            inner: head.inner,
            preheader: head.preheader,
            exit: head.exit,
            index: head.index,
            array,
            element,
            statements,
            reads,
            writes,
            store,
            loads,
        })
    }
}

fn record(module: &mir::Module, ty: &mir::Type) -> bool {
    let mir::Type::Struct(id) = ty else {
        return false;
    };
    let mir::StructRepresentation::Declared(def) = &module.structs[*id].representation else {
        return false;
    };
    def.c_layout.is_none()
        && !def.fields.is_empty()
        && def.fields.iter().all(|f| match f.ty {
            mir::Type::Integer(_) | mir::Type::Boolean => true,
            mir::Type::Struct(id) => matches!(
                module.structs[id].representation,
                mir::StructRepresentation::Intrinsic(mir::IntrinsicStructRepresentation::Float(_))
            ),
            _ => false,
        })
}
