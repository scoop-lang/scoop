use super::*;
use crate::cfg::CallSiteKind;

/// Number the original CFG without introducing executable blocks or statements.
/// Previously numbered operations can move into a generated coroutine driver.
pub(super) fn positions(
    plan: mir::ProfilePlanId,
    function: &mut mir::Function,
    order: &[mir::BlockId],
    sites: &mut [CallSite],
) -> Vec<Position> {
    let mut positions = Vec::new();
    let mut marker = |kind| {
        let position = u32::try_from(positions.len()).expect("logical positions fit u32");
        positions.push(Position { kind });
        mir::ProfileMarker {
            step: std::num::NonZeroU32::MIN,
            relation: None,
            site: mir::ProfileSite { plan, position },
            kind,
            inlined_at: Vec::new(),
        }
    };
    function.body.profile_entry = Some(marker(PositionKind::Entry));
    let mut sites_at = HashMap::<_, Vec<_>>::new();
    for site in sites {
        sites_at
            .entry((site.block, site.statement))
            .or_default()
            .push(site);
    }
    for &id in order {
        let block = &mut function.body.blocks[id];
        block
            .profile
            .get_or_insert_with(|| Box::new(marker(PositionKind::Block)));
        for index in 0..=block.statements.len() {
            let mut registrations = sites_at.remove(&(id, index)).unwrap_or_default();
            for site in &mut registrations {
                if matches!(site.kind, CallSiteKind::Suspend(_)) {
                    site.profile = Some(marker(PositionKind::Call));
                }
            }
            if let Some(mir::Statement {
                kind: mir::StatementKind::Call(effect),
                ..
            }) = block.statements.get_mut(index)
            {
                let origin = effect
                    .call_mut()
                    .profile
                    .get_or_insert_with(|| Box::new(marker(PositionKind::Call)));
                for site in registrations {
                    if matches!(site.kind, CallSiteKind::Call) {
                        site.profile = Some((**origin).clone());
                    }
                }
            }
        }
        mir::visit_block_exprs_mut(block, &mut |expression| {
            if let mir::ExprKind::StringCopy(copy, site) = &mut expression.kind
                && matches!(
                    copy.as_ref(),
                    mir::StringCopyOperation::StringIntoBytes { .. }
                        | mir::StringCopyOperation::BytePrefixIntoBytes { .. }
                        | mir::StringCopyOperation::ByteRangeIntoBytes { .. }
                        | mir::StringCopyOperation::RawIntoBytes { .. }
                )
            {
                site.get_or_insert_with(|| Box::new(marker(PositionKind::ByteCopy)));
            }
        });
        match &mut block.terminator {
            mir::Terminator::Branch { profile, .. } => {
                profile.get_or_insert_with(|| {
                    Box::new([
                        marker(PositionKind::ThenEdge),
                        marker(PositionKind::ElseEdge),
                    ])
                });
            }
            mir::Terminator::Switch { profile, cases, .. } => {
                profile.get_or_insert_with(|| {
                    let otherwise = marker(PositionKind::SwitchDefault);
                    let values: std::collections::BTreeSet<_> =
                        cases.iter().map(|(bits, _)| *bits).collect();
                    Box::new(scoop_profile::SwitchEdges {
                        otherwise,
                        cases: values
                            .into_iter()
                            .map(|bits| (bits, marker(PositionKind::SwitchCase(bits))))
                            .collect(),
                    })
                });
            }
            _ => {}
        }
    }
    positions
}

/// Generate materializes probes only after the common logical layout (including
/// generated callables) is complete. Use keeps the original executable CFG.
pub(super) fn materialize(function: &mut mir::Function) {
    let body = &mut function.body;
    let mut branches = Vec::new();
    let mut switches = Vec::new();
    for (id, block) in body.blocks.iter_mut() {
        let mut origin = block
            .profile
            .as_deref()
            .cloned()
            .map(mir::ProfileMarker::statement);
        let original = std::mem::take(&mut block.statements);
        let mut statements = Vec::with_capacity(original.len() + usize::from(origin.is_some()));
        let landing_pad = original.first().is_some_and(|s| {
            matches!(
                s.kind,
                mir::StatementKind::Eh(mir::EhStatement::LandingPad { .. })
            )
        });
        if !landing_pad {
            statements.extend(origin.take());
        }
        for statement in original {
            if let mir::StatementKind::Call(effect) = &statement.kind
                && let Some(marker) = effect.call().profile.as_deref()
            {
                statements.push(marker.clone().statement());
            }
            statements.push(statement);
            statements.extend(origin.take());
        }
        block.statements = statements;
        if let mir::Terminator::Branch {
            profile: Some(edges),
            then_block,
            else_block,
            ..
        } = &block.terminator
        {
            branches.push((id, (**edges).clone(), *then_block, *else_block));
        }
        if let mir::Terminator::Switch {
            profile: Some(origins),
            cases,
            otherwise,
            ..
        } = &block.terminator
        {
            switches.push((id, origins.clone(), cases.clone(), *otherwise));
        }
    }
    for (id, [taken, other], then_block, else_block) in branches {
        let targets = (edge(body, taken, then_block), edge(body, other, else_block));
        let mir::Terminator::Branch {
            then_block,
            else_block,
            ..
        } = &mut body.blocks[id].terminator
        else {
            unreachable!()
        };
        (*then_block, *else_block) = targets;
    }
    for (id, origins, cases, otherwise) in switches {
        let default = edge(body, origins.otherwise, otherwise);
        let targets = cases
            .into_iter()
            .map(|(bits, target)| (bits, edge(body, origins.cases[&bits].clone(), target)))
            .collect();
        let mir::Terminator::Switch {
            cases, otherwise, ..
        } = &mut body.blocks[id].terminator
        else {
            unreachable!()
        };
        *cases = targets;
        *otherwise = default;
    }
    if let Some(entry) = body.profile_entry.take() {
        body.entry = edge(body, entry, body.entry);
    }
}

fn edge(body: &mut mir::Body, marker: mir::ProfileMarker, target: mir::BlockId) -> mir::BlockId {
    body.blocks.alloc(mir::BasicBlock {
        profile: None,
        name: "profile".into(),
        terminator_origin: Default::default(),
        statements: vec![marker.statement()],
        terminator: mir::Terminator::Goto(target),
        unwind: None,
    })
}
