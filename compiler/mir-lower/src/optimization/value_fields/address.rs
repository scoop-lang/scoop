//! Give a binding its own writable place at the first observable address.
//! Normal edges entering a region with a materialized place initialize it once.
//! Exceptional edges never acquire an instruction before their landing pad.

use std::collections::{BTreeMap, BTreeSet};

use super::{LocalValueRegistry, Storage, index, mir};
use crate::optimization::{
    allocation::{ControlFlow, defined_local},
    graph,
};

pub(super) fn run(
    id: mir::FunctionId,
    function: &mut mir::Function,
    owner: scoop_identity::CallableMaterialization,
    registry: &mut LocalValueRegistry,
) {
    let mut addressed = BTreeSet::new();
    for (_, block) in function.body.blocks.iter() {
        mir::visit_block_exprs(block, &mut |e| {
            if let mir::ExprKind::AddressOf { local, .. } = e.kind
                && matches!(
                    function.body.locals[local].ty,
                    mir::Type::Struct(_) | mir::Type::Tuple(_)
                )
            {
                addressed.insert(local);
            }
        });
    }
    for local in addressed {
        if let Some(plan) = Plan::new(function, local) {
            plan.apply(id, function, local, owner, registry);
        }
    }
}

struct Plan {
    first: BTreeMap<mir::BlockId, usize>,
    entered: BTreeSet<mir::BlockId>,
    edges: BTreeSet<(mir::BlockId, mir::BlockId)>,
}

impl Plan {
    fn new(function: &mir::Function, local: mir::LocalId) -> Option<Self> {
        let body = &function.body;
        let mut first = BTreeMap::new();
        let mut definition = None;
        let mut projections = BTreeSet::new();
        for (id, block) in body.blocks.iter() {
            let mut observe = |e: &mir::Expr, at| match &e.kind {
                mir::ExprKind::AddressOf { local: l, .. } if *l == local => {
                    first.entry(id).or_insert(at);
                }
                mir::ExprKind::FieldAccess { receiver, .. } if matches!(receiver.kind,mir::ExprKind::Local(l) if l==local) =>
                {
                    projections.insert(id);
                }
                _ => {}
            };
            for (at, statement) in block.statements.iter().enumerate() {
                if defined_local(statement) == Some(local) && definition.is_none() {
                    definition = Some((id, at));
                }
                mir::visit_statement_exprs(statement, &mut |e| observe(e, at));
            }
            mir::visit_terminator_exprs(&block.terminator, &mut |e| {
                observe(e, block.statements.len())
            });
        }
        let edges = graph::block_edges(body);
        let cyclic = graph::cyclic_nodes(&edges);
        let mut entered = BTreeSet::new();
        let mut pending: Vec<_> = first.keys().copied().collect();
        while let Some(block) = pending.pop() {
            if cyclic[index(block)] {
                return None;
            }
            let b = &body.blocks[block];
            for to in b.terminator.successors().chain(b.unwind) {
                if entered.insert(to) {
                    pending.push(to);
                }
            }
        }
        if projections
            .iter()
            .all(|id| entered.contains(id) || first.contains_key(id))
        {
            return None;
        }
        let parameter = function.params.iter().any(|p| p.local == local);
        let control = ControlFlow::new(body);
        let available = |block, at| {
            parameter
                || definition.is_some_and(|(def, n)| {
                    if def == block {
                        n < at
                    } else {
                        control.block_dominates(index(def), index(block))
                            && body.blocks[def].unwind.is_none()
                    }
                })
        };
        let mut crossing = BTreeSet::new();
        for (id, b) in body.blocks.iter() {
            if entered.contains(&id) {
                continue;
            }
            if let Some(at) = first.get_mut(&id) {
                // The exceptional successor can run before a later statement.
                // Initialize on entry when that handler shares the place.
                if b.unwind.is_some() {
                    if !available(id, 0) {
                        return None;
                    }
                    *at = 0;
                }
                continue;
            }
            if b.unwind.is_some_and(|to| entered.contains(&to)) {
                return None;
            }
            for to in b.terminator.normal_successors() {
                if entered.contains(&to) {
                    if !available(id, b.statements.len()) {
                        return None;
                    }
                    crossing.insert((id, to));
                }
            }
        }
        Some(Self {
            first,
            entered,
            edges: crossing,
        })
    }

    fn apply(
        self,
        id: mir::FunctionId,
        function: &mut mir::Function,
        local: mir::LocalId,
        owner: scoop_identity::CallableMaterialization,
        registry: &mut LocalValueRegistry,
    ) {
        let body = &mut function.body;
        let ty = body.locals[local].ty.clone();
        let spill = Storage {
            locals: &mut body.locals,
            function: id,
            owner,
            registry,
        }
        .local(format!("$address.{}", index(local)), ty.clone(), true);
        let initialize = || mir::Statement {
            debug_origin: mir::DebugOrigin::Generated,
            span: mir::SourceSpan::new(0, 0).expect("empty generated span"),
            kind: mir::StatementKind::ValDecl {
                local: spill,
                init: mir::Expr::local(local, ty.clone()),
            },
        };
        let mut rewrite = |e: &mut mir::Expr| {
            if let mir::ExprKind::Local(id) | mir::ExprKind::AddressOf { local: id, .. } =
                &mut e.kind
                && *id == local
            {
                *id = spill;
            }
        };
        for (block, b) in body.blocks.iter_mut() {
            let entered = self.entered.contains(&block);
            let start = if entered {
                0
            } else if let Some(at) = self.first.get(&block) {
                *at
            } else {
                continue;
            };
            for statement in &mut b.statements[start..] {
                mir::visit_statement_exprs_mut(statement, &mut rewrite);
                match &mut statement.kind {
                    mir::StatementKind::ValDecl { local: l, .. }
                    | mir::StatementKind::Assign { local: l, .. }
                    | mir::StatementKind::Call(mir::CallEffect::Value { destination: l, .. })
                        if *l == local =>
                    {
                        *l = spill
                    }
                    _ => {}
                }
            }
            mir::visit_terminator_exprs_mut(&mut b.terminator, &mut rewrite);
            if !entered {
                b.statements.insert(start, initialize());
            }
        }
        for (from, to) in self.edges {
            let edge = body.blocks.alloc(mir::BasicBlock {
                profile: None,
                name: "address.materialize".into(),
                statements: vec![initialize()],
                terminator: mir::Terminator::Goto(to),
                unwind: None,
                terminator_origin: mir::DebugOrigin::Generated,
            });
            let replace = |id: &mut mir::BlockId| {
                if *id == to {
                    *id = edge;
                }
            };
            match &mut body.blocks[from].terminator {
                mir::Terminator::Goto(id) => replace(id),
                mir::Terminator::Branch {
                    then_block,
                    else_block,
                    ..
                } => {
                    replace(then_block);
                    replace(else_block);
                }
                mir::Terminator::Switch {
                    cases, otherwise, ..
                } => {
                    for (_, id) in cases {
                        replace(id);
                    }
                    replace(otherwise);
                }
                _ => unreachable!("only normal edges acquire a materialization block"),
            }
        }
    }
}
