//! Forward discriminants and payloads of one immutable enum snapshot.

use std::collections::{HashMap, HashSet, VecDeque};

use super::{constants, flow, graph, mir, simplify};
use graph::index;

type Payload = (mir::LocalId, mir::MirVariantRef, u32);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operand {
    Local(mir::LocalId),
    Constant(constants::Constant),
}

fn operand(expr: &mir::Expr, stable: &[bool]) -> Option<Operand> {
    match expr.kind {
        mir::ExprKind::Local(id) if stable[index(id)] => Some(Operand::Local(id)),
        _ => constants::evaluate(expr, |_| None).map(Operand::Constant),
    }
}

fn subject(expr: &mir::Expr, stable: &[bool]) -> Option<mir::LocalId> {
    if let mir::ExprKind::Local(id) = expr.kind
        && stable[index(id)]
    {
        Some(id)
    } else {
        None
    }
}

fn test(expr: &mir::Expr, stable: &[bool]) -> Option<(mir::LocalId, mir::MirVariantRef)> {
    if let mir::ExprKind::VariantTest { operand, variant } = &expr.kind {
        Some((subject(operand, stable)?, *variant))
    } else {
        None
    }
}

fn payload(expr: &mir::Expr, stable: &[bool]) -> Option<Payload> {
    if let mir::ExprKind::VariantPayloadProject { operand, field } = &expr.kind {
        Some((
            subject(operand, stable)?,
            field.variant(),
            field.field_index(),
        ))
    } else {
        None
    }
}

#[derive(Clone, Default)]
struct Facts {
    tags: HashMap<mir::LocalId, mir::MirVariantRef>,
    payloads: HashMap<Payload, Operand>,
}

impl Facts {
    fn intersect(&mut self, other: &Self) -> bool {
        let previous = self.tags.len() + self.payloads.len();
        self.tags.retain(|k, v| other.tags.get(k) == Some(v));
        self.payloads
            .retain(|k, v| other.payloads.get(k) == Some(v));
        previous != self.tags.len() + self.payloads.len()
    }

    fn learn(&mut self, statement: &mir::Statement, stable: &[bool]) {
        let (local, value) = match &statement.kind {
            mir::StatementKind::ValDecl { local, init }
            | mir::StatementKind::Assign { local, value: init } => (*local, init),
            _ => return,
        };
        if !stable[index(local)] {
            return;
        }
        if let mir::ExprKind::VariantConstruct { variant, fields } = &value.kind {
            self.tags.insert(local, *variant);
            for (i, field) in fields.iter().enumerate() {
                if let Some(value) = operand(field, stable) {
                    self.payloads.insert((local, *variant, i as u32), value);
                }
            }
        } else if let Some(key) = payload(value, stable) {
            self.payloads.entry(key).or_insert(Operand::Local(local));
        }
    }

    fn rewrite(&self, expr: &mut mir::Expr, stable: &[bool]) -> bool {
        if let Some((id, variant)) = test(expr, stable)
            && let Some(known) = self.tags.get(&id)
        {
            expr.kind = mir::ExprKind::BoolLiteral(variant == *known);
            true
        } else if let Some(value) = payload(expr, stable).and_then(|key| self.payloads.get(&key)) {
            expr.kind = match value {
                Operand::Local(local) => mir::ExprKind::Local(*local),
                Operand::Constant(value) => value.expression().kind,
            };
            true
        } else {
            false
        }
    }
}

fn solve(body: &mir::Body, stable: &[bool]) -> Vec<Option<Facts>> {
    let mut incoming = vec![None; body.blocks.len()];
    let ids: Vec<_> = body.blocks.iter().map(|(id, _)| id).collect();
    let mut pending = VecDeque::from([body.entry]);
    let mut queued = vec![false; body.blocks.len()];
    queued[index(body.entry)] = true;
    incoming[index(body.entry)] = Some(Facts::default());
    while let Some(id) = pending.pop_front() {
        queued[index(id)] = false;
        let block = &body.blocks[id];
        let mut state = incoming[index(id)]
            .as_ref()
            .expect("queued block is reachable")
            .clone();
        let mut propagate = |target, facts: &Facts| {
            let target_state = &mut incoming[index(target)];
            let changed = match target_state {
                Some(previous) => previous.intersect(facts),
                empty => {
                    *empty = Some(facts.clone());
                    true
                }
            };
            if changed && !queued[index(target)] {
                queued[index(target)] = true;
                pending.push_back(target);
            }
        };
        // A call may throw before a later declaration in this block.
        if let Some(target) = block.unwind {
            propagate(target, &state);
        }
        for statement in &block.statements {
            state.learn(statement, stable);
        }
        if let mir::Terminator::Branch {
            cond,
            then_block,
            else_block,
            ..
        } = &block.terminator
            && let Some((local, variant)) = test(cond, stable)
        {
            match state.tags.get(&local) {
                Some(known) => propagate(
                    if *known == variant {
                        *then_block
                    } else {
                        *else_block
                    },
                    &state,
                ),
                None => {
                    propagate(*else_block, &state);
                    state.tags.insert(local, variant);
                    propagate(*then_block, &state);
                }
            }
        } else {
            for successor in graph::terminator_edges(&block.terminator) {
                propagate(ids[successor], &state);
            }
        }
    }
    incoming
}

pub(super) fn run(module: &mut mir::Module) {
    let types = flow::ModuleTypes::new(module);
    let ids: Vec<_> = module.functions.iter().map(|(id, _)| id).collect();
    for id in ids {
        let function = &mut module.functions[id];
        if !function.body.blocks.iter().any(|(_, b)| {
            matches!(&b.terminator,mir::Terminator::Branch{cond,..}
            if matches!(cond.kind,mir::ExprKind::VariantTest{..}))
        }) {
            continue;
        }
        let mut addressed = HashSet::new();
        for (_, block) in function.body.blocks.iter() {
            mir::visit_block_exprs(block, &mut |expr| {
                if let mir::ExprKind::AddressOf { local, .. } = expr.kind {
                    addressed.insert(local);
                }
            });
        }
        let stable = flow::stability::locals(function, &addressed);
        let incoming = solve(&function.body, &stable);
        let mut changed = false;
        for ((_, block), state) in function.body.blocks.iter_mut().zip(incoming) {
            let Some(mut state) = state else { continue };
            for statement in &mut block.statements {
                mir::visit_statement_exprs_mut(statement, &mut |e| {
                    changed |= state.rewrite(e, &stable)
                });
                state.learn(statement, &stable);
            }
            mir::visit_terminator_exprs_mut(&mut block.terminator, &mut |e| {
                changed |= state.rewrite(e, &stable)
            });
            if let mir::Terminator::Branch {
                cond,
                then_block,
                else_block,
                ..
            } = &block.terminator
                && let mir::ExprKind::BoolLiteral(value) = cond.kind
            {
                block.terminator =
                    mir::Terminator::Goto(if value { *then_block } else { *else_block });
                changed = true;
            }
        }
        if !changed {
            continue;
        }
        let mut body = simplify::body(module, &module.functions[id], types).0;
        let mut used = addressed;
        for (_, block) in body.blocks.iter() {
            mir::visit_block_exprs(block, &mut |e| {
                if let mir::ExprKind::Local(local) = e.kind {
                    used.insert(local);
                }
            });
        }
        for (_, block) in body.blocks.iter_mut() {
            block.statements.retain(|s| !matches!(&s.kind,
                mir::StatementKind::ValDecl{local,init:mir::Expr{kind:mir::ExprKind::VariantConstruct{fields,..},..}}
                if !used.contains(local) && fields.iter().all(|e| operand(e,&stable).is_some())));
        }
        module.functions[id].body = body;
    }
}
