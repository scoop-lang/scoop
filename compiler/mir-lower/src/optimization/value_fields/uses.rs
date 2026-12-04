use std::collections::{BTreeSet, HashMap};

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
    let mut copies: HashMap<mir::LocalId, Vec<mir::LocalId>> = HashMap::new();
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
                    if let mir::ExprKind::Local(source) = init.kind {
                        copies.entry(source).or_default().push(*local);
                    } else {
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
    // A copy of an opaque or address-observed source may contain padding
    // written independently of its fields. Preserve those bytes when the
    // copy is subsequently observed as a whole, including through aliases.
    let mut pending: Vec<_> = copies
        .keys()
        .copied()
        .filter(|id| {
            let source = &uses[index(*id)];
            source.parameter || source.keep_storage
        })
        .collect();
    while let Some(source) = pending.pop() {
        if let Some(destinations) = copies.remove(&source) {
            for destination in destinations {
                let used = &mut uses[index(destination)];
                used.keep_storage |= used.reads != used.projections;
                pending.push(destination);
            }
        }
    }
    uses
}
