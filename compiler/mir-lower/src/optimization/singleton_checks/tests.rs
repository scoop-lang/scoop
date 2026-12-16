use super::*;

fn call(callee: mir::Callee) -> mir::Statement {
    mir::Statement {
        debug_origin: Default::default(),
        span: mir::SourceSpan::new(0, 0).unwrap(),
        kind: mir::StatementKind::Call(mir::CallEffect::Unit(mir::Call {
            profile: None,
            target: mir::CallTarget::Direct(callee),
            args: vec![],
        })),
    }
}

#[test]
fn intersect_successful_checks_at_joins_and_keep_ordinary_calls() {
    let local = mir::FunctionId::from_raw(0.into());
    let imported = mir::ExternalCallableUseId::from_raw(0.into());
    let ensures = HashSet::from([Ensure::Local(local), Ensure::External(imported)]);
    let a = call(mir::Callee::User(local));
    let b = call(mir::Callee::External(imported));
    let other = call(mir::Callee::User(mir::FunctionId::from_raw(1.into())));
    let mut body = mir::Body::unreachable(Default::default());
    let entry = body.entry;
    let left = body.blocks.alloc(body.blocks[entry].clone());
    let right = body.blocks.alloc(body.blocks[entry].clone());
    let join = body.blocks.alloc(body.blocks[entry].clone());
    body.blocks[entry].terminator = mir::Terminator::Branch {
        profile: None,
        weights: None,
        cond: mir::Expr::bool(true),
        then_block: left,
        else_block: right,
    };
    body.blocks[left].statements = vec![a.clone(), b.clone()];
    body.blocks[right].statements = vec![a.clone()];
    for id in [left, right] {
        body.blocks[id].terminator = mir::Terminator::Goto(join);
    }
    body.blocks[join].statements = vec![a, b.clone(), other.clone(), b, other];
    eliminate(&mut body, &ensures);
    let remaining = &body.blocks[join].statements;
    assert_eq!(remaining.len(), 3);
    assert!(matches!(check(&remaining[0], &ensures), Some(Ensure::External(id)) if id == imported));
    assert!(remaining[1..].iter().all(|s| check(s, &ensures).is_none()));
}

#[test]
fn a_failed_ensure_does_not_initialize_the_handler_or_the_next_iteration() {
    let id = mir::FunctionId::from_raw(0.into());
    let ensure = call(mir::Callee::User(id));
    let mut body = mir::Body::unreachable(Default::default());
    let entry = body.entry;
    let header = body.blocks.alloc(body.blocks[entry].clone());
    let handler = body.blocks.alloc(body.blocks[entry].clone());
    body.blocks[entry].terminator = mir::Terminator::Goto(header);
    body.blocks[header].statements = vec![ensure.clone(), ensure.clone()];
    body.blocks[header].unwind = Some(handler);
    body.blocks[header].terminator = mir::Terminator::Goto(header);
    body.blocks[handler].statements = vec![ensure];
    eliminate(&mut body, &HashSet::from([Ensure::Local(id)]));
    assert_eq!(body.blocks[header].statements.len(), 1);
    assert_eq!(body.blocks[handler].statements.len(), 1);
}
