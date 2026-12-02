use std::collections::BTreeSet;

use super::{constructor, index, mir, projection};

#[derive(Default)]
pub(super) struct Uses {
    pub(super) parameter: bool,
    pub(super) defined: bool,
    pub(super) keep_storage: bool,
    pub(super) reads: usize,
    pub(super) projections: usize,
    pub(super) fields: BTreeSet<u32>,
}

fn record(uses: &mut [Uses], expr: &mir::Expr) {
    if let Some((local, field)) = projection(expr) {
        let used = &mut uses[index(local)];
        used.projections += 1;
        used.fields.insert(field);
    }
    match expr.kind {
        mir::ExprKind::Local(local) => uses[index(local)].reads += 1,
        mir::ExprKind::AddressOf { local, .. } => uses[index(local)].keep_storage = true,
        _ => {}
    }
}

pub(super) fn collect(function: &mir::Function) -> Vec<Uses> {
    let mut uses: Vec<_> = function
        .body
        .locals
        .iter()
        .map(|_| Uses::default())
        .collect();
    for parameter in &function.params {
        uses[index(parameter.local)].parameter = true;
    }
    for (_, block) in function.body.blocks.iter() {
        for statement in &block.statements {
            match &statement.kind {
                mir::StatementKind::ValDecl { local, init }
                | mir::StatementKind::Assign { local, value: init } => {
                    let used = &mut uses[index(*local)];
                    used.defined = true;
                    if let Some(args) = constructor(init) {
                        for (field, arg) in args.iter().enumerate() {
                            if projection(arg) != Some((*local, field as u32)) {
                                mir::visit_expr(arg, &mut |e| record(&mut uses, e));
                            }
                        }
                        continue;
                    }
                    if !matches!(init.kind, mir::ExprKind::Local(_)) {
                        used.keep_storage = true;
                    }
                }
                mir::StatementKind::Call(mir::CallEffect::Value { destination, .. }) => {
                    uses[index(*destination)].keep_storage = true;
                }
                _ => {}
            }
            mir::visit_statement_exprs(statement, &mut |e| record(&mut uses, e));
        }
        mir::visit_terminator_exprs(&block.terminator, &mut |e| record(&mut uses, e));
    }
    uses
}
