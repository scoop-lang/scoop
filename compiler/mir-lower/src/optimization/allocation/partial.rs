//! Keep constructor work in place and materialize a class only on the escaping arm.

mod exit;
mod rewrite;

use crate::optimization::observation::Observer;

use super::{
    graph, index, inline, mir,
    origins::{Site, defined_local},
};
use crate::local_values::LocalValueRegistry;

struct Candidate {
    site: Site,
    object: mir::LocalId,
    class: mir::ClassId,
}

struct Plan {
    branch: mir::BlockId,
    fast_on_true: bool,
    exit: mir::BlockId,
    escape: mir::BlockId,
    writes: Vec<(Site, u32)>,
}

pub(in crate::optimization) fn sink_conditional(
    module: &mut mir::Module,
    registry: &mut LocalValueRegistry,
    observer: Option<&Observer<'_>>,
    inliner: Option<&inline::Session>,
) {
    let ids: Vec<_> = module.functions.iter().map(|(id, _)| id).collect();
    for id in ids {
        let Some(owner) = inline::owner(module, id) else {
            continue;
        };
        let function = &mut module.functions[id];
        let mut candidates = Vec::new();
        for (block, body) in function.body.blocks.iter() {
            for (statement, node) in body.statements.iter().enumerate().rev() {
                let (object, value) = match &node.kind {
                    mir::StatementKind::ValDecl { local, init } => (*local, init),
                    mir::StatementKind::Assign { local, value } => (*local, value),
                    _ => continue,
                };
                if let mir::ExprKind::ClassAlloc { class_id } = value.kind
                    && module.classes[class_id].release_policy == mir::ReleasePolicy::None
                    && matches!(
                        module.classes[class_id].representation,
                        mir::ClassRepresentation::Declared(_)
                    )
                {
                    candidates.push(Candidate {
                        site: Site { block, statement },
                        object,
                        class: class_id,
                    });
                }
            }
        }
        if candidates.is_empty() {
            continue;
        }
        let mut definitions = vec![0usize; function.body.locals.len()];
        let mut addressed = vec![false; function.body.locals.len()];
        for block in function.body.blocks.values() {
            for statement in &block.statements {
                if let Some(local) = defined_local(statement) {
                    definitions[index(local)] += 1;
                }
            }
            mir::visit_block_exprs(block, &mut |expr| {
                if let mir::ExprKind::AddressOf { local, .. } = expr.kind {
                    addressed[index(local)] = true;
                }
            });
        }
        let mut cfg = Branches::new(&function.body);
        for candidate in candidates {
            if definitions[index(candidate.object)] != 1 || addressed[index(candidate.object)] {
                continue;
            }
            let mir::ClassRepresentation::Declared(class) =
                &module.classes[candidate.class].representation
            else {
                continue;
            };
            if let Some(plan) = plan(&function.body, &cfg, &candidate, class.fields.len()) {
                if let Some(observer) = observer {
                    let statement = &function.body.blocks[candidate.site.block].statements
                        [candidate.site.statement];
                    super::observation::conditional(
                        observer,
                        inliner,
                        id,
                        candidate.site,
                        statement.span,
                        candidate.class,
                    );
                }
                rewrite::apply(function, id, owner, registry, candidate, class, plan);
                cfg = Branches::new(&function.body);
            }
        }
    }
}

struct Branches {
    incoming: Vec<usize>,
    edges: Vec<Vec<usize>>,
    polls: Vec<bool>,
}

impl Branches {
    fn new(body: &mir::Body) -> Self {
        let edges = graph::block_edges(body);
        let mut incoming = vec![0; edges.len()];
        for &target in edges.iter().flatten() {
            incoming[target] += 1;
        }
        let mut polls = vec![false; edges.len()];
        for header in &body.loop_header_polls {
            polls[index(header.header())] = true;
        }
        Self {
            incoming,
            edges,
            polls,
        }
    }
}

fn plan(body: &mir::Body, cfg: &Branches, candidate: &Candidate, fields: usize) -> Option<Plan> {
    let mut block = candidate.site.block;
    let mut start = candidate.site.statement + 1;
    let mut initialized = vec![false; fields];
    let mut writes = Vec::new();
    loop {
        let node = &body.blocks[block];
        if node.unwind.is_some() || cfg.polls[index(block)] {
            return None;
        }
        for (statement, value) in node.statements.iter().enumerate().skip(start) {
            if let mir::StatementKind::FieldSet {
                object,
                index: field,
                value: rhs,
            } = &value.kind
                && is_local(object, candidate.object)
            {
                if mentions(rhs, candidate.object) {
                    return None;
                }
                initialized[*field as usize] = true;
                writes.push((Site { block, statement }, *field));
            } else {
                let mut exposed = false;
                mir::visit_statement_exprs(value, &mut |e| {
                    exposed |= is_local(e, candidate.object)
                });
                if exposed {
                    return None;
                }
            }
        }
        match &node.terminator {
            mir::Terminator::Goto(next)
                if *next != candidate.site.block && cfg.incoming[index(*next)] == 1 =>
            {
                block = *next;
                start = 0;
            }
            mir::Terminator::Branch {
                cond,
                then_block,
                else_block,
                ..
            } if then_block != else_block
                && initialized.iter().all(|&ok| ok)
                && !mentions(cond, candidate.object) =>
            {
                let yes = exit::scalar_exit(body, cfg, *then_block, candidate);
                let no = exit::scalar_exit(body, cfg, *else_block, candidate);
                let (fast_on_true, exit, escape) = match (yes, no) {
                    (Some(exit), None) => (true, exit, *else_block),
                    (None, Some(exit)) => (false, exit, *then_block),
                    _ => return None,
                };
                return Some(Plan {
                    branch: block,
                    fast_on_true,
                    exit,
                    escape,
                    writes,
                });
            }
            _ => return None,
        }
    }
}

fn is_local(expr: &mir::Expr, object: mir::LocalId) -> bool {
    matches!(expr.kind, mir::ExprKind::Local(id) if id == object)
}

fn mentions(expr: &mir::Expr, object: mir::LocalId) -> bool {
    let mut used = false;
    mir::visit_expr(expr, &mut |e| used |= is_local(e, object));
    used
}
