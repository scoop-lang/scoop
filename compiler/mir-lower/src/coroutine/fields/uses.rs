use super::*;

pub(super) struct Fields {
    pub fields: BTreeMap<u32, mir::Type>,
    pub whole_before: bool,
}

#[derive(Default)]
struct Uses {
    field_count: usize,
    before: usize,
    after: usize,
    before_fields: BTreeMap<u32, usize>,
    after_fields: BTreeMap<u32, (usize, mir::Type)>,
}

// Include the failure successor even when registration is the last operation
// in the block. A backedge can turn the block's prefix into a resumed path.
fn resumed_suffixes(body: &mir::Body, sites: &[SuspendSite]) -> Vec<usize> {
    let mut starts = vec![usize::MAX; body.blocks.len()];
    let mut pending: Vec<_> = sites
        .iter()
        .map(|s| {
            (
                s.resume.block,
                s.resume.statement + usize::from(matches!(s.kind, SuspendKind::Call(_))),
            )
        })
        .collect();
    while let Some((id, start)) = pending.pop() {
        if start >= starts[index(id)] {
            continue;
        }
        starts[index(id)] = start;
        let block = &body.blocks[id];
        pending.extend(
            block
                .terminator
                .successors()
                .chain(block.unwind)
                .map(|to| (to, 0)),
        );
    }
    starts
}

pub(super) fn select(
    function: &mir::Function,
    structs: &Arena<mir::StructDef>,
    sites: &[SuspendSite],
    calls: &[CallSite],
) -> BTreeMap<mir::LocalId, Fields> {
    let body = &function.body;
    let mut uses = BTreeMap::new();
    for &local in sites.iter().flat_map(|s| &s.resume.live_after) {
        let count = match &body.locals[local].ty {
            mir::Type::Tuple(fields) => fields.len(),
            mir::Type::Struct(id) => match &structs[*id].representation {
                mir::StructRepresentation::Declared(s) => s.fields.len(),
                _ => continue,
            },
            _ => continue,
        };
        if count > 1 {
            uses.entry(local).or_insert_with(|| Uses {
                field_count: count,
                ..Default::default()
            });
        }
    }
    if uses.is_empty() {
        return BTreeMap::new();
    }
    let mut reserved = HashSet::new();
    for site in calls {
        liveness::pending_uses(&site.pending, &mut reserved);
        if let CallSiteKind::Suspend(SuspendCall::Registration {
            receiver,
            destination,
            ..
        }) = &site.kind
        {
            reserved.extend(*destination);
            mir::visit_expr(receiver, &mut |expr| {
                if let mir::ExprKind::Local(id) | mir::ExprKind::AddressOf { local: id, .. } =
                    expr.kind
                {
                    reserved.insert(id);
                }
            });
        }
    }
    let starts = resumed_suffixes(body, sites);
    let mut observe = |expr: &mir::Expr, after: bool| match expr.kind {
        mir::ExprKind::AddressOf { local, .. } => {
            reserved.insert(local);
        }
        mir::ExprKind::Local(local) => {
            if let Some(u) = uses.get_mut(&local) {
                if after {
                    u.after += 1;
                } else {
                    u.before += 1;
                }
            }
        }
        _ => {
            if let Some((local, i)) = field(expr)
                && let Some(u) = uses.get_mut(&local)
            {
                if after {
                    u.after_fields
                        .entry(i)
                        .or_insert_with(|| (0, expr.ty.clone()))
                        .0 += 1;
                } else {
                    *u.before_fields.entry(i).or_default() += 1;
                }
            }
        }
    };
    for (id, block) in body.blocks.iter() {
        let start = starts[index(id)];
        for (i, stmt) in block.statements.iter().enumerate() {
            mir::visit_statement_exprs(stmt, &mut |e| observe(e, i >= start));
        }
        mir::visit_terminator_exprs(&block.terminator, &mut |e| {
            observe(e, block.statements.len() >= start)
        });
    }
    uses.into_iter()
        .filter_map(|(id, u)| {
            if reserved.contains(&id)
                || u.after_fields.is_empty()
                || u.after_fields.len() == u.field_count
                || u.after != u.after_fields.values().map(|(n, _)| *n).sum::<usize>()
            {
                return None;
            }
            let covered_before: usize = u
                .after_fields
                .keys()
                .filter_map(|i| u.before_fields.get(i))
                .sum();
            Some((
                id,
                Fields {
                    whole_before: u.before != covered_before,
                    fields: u
                        .after_fields
                        .into_iter()
                        .map(|(i, (_, ty))| (i, ty))
                        .collect(),
                },
            ))
        })
        .collect()
}
