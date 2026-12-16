use super::*;

fn statement(kind: mir::StatementKind) -> mir::Statement {
    mir::Statement {
        debug_origin: Default::default(),
        span: mir::SourceSpan::new(0, 0).unwrap(),
        kind,
    }
}

#[test]
fn forward_only_private_single_use_call_results_across_branches() {
    let ty = mir::Type::Tuple(vec![mir::Type::String; 3]);
    let mut body = mir::Body::unreachable(Default::default());
    let mut local = |name: &str| {
        body.locals.alloc(mir::Local {
            debug_variable: Default::default(),
            name: name.to_string(),
            mutable: true,
            ty: ty.clone(),
        })
    };
    let result = local("result");
    let first = local("first");
    let second = local("second");
    let read = |id| mir::Expr::new(ty.clone(), mir::ExprKind::Local(id));
    let entry = body.entry;
    let left = body.blocks.alloc(body.blocks[entry].clone());
    let right = body.blocks.alloc(body.blocks[entry].clone());
    let end = body.blocks.alloc(body.blocks[entry].clone());
    body.blocks[entry].terminator = mir::Terminator::Branch {
        profile: None,
        weights: None,
        cond: mir::Expr::bool(true),
        then_block: left,
        else_block: right,
    };
    for (block, source) in [(left, first), (right, second)] {
        body.blocks[block].statements = vec![
            statement(mir::StatementKind::Call(mir::CallEffect::Value {
                destination: source,
                call: mir::Call {
                    profile: None,
                    target: mir::CallTarget::Direct(mir::Callee::User(mir::FunctionId::from_raw(
                        0.into(),
                    ))),
                    args: vec![],
                },
            })),
            statement(mir::StatementKind::Assign {
                local: result,
                value: read(source),
            }),
        ];
        body.blocks[block].terminator = mir::Terminator::Goto(end);
    }
    body.blocks[end]
        .statements
        .push(statement(mir::StatementKind::Expr(read(result))));
    body.blocks[end].terminator = mir::Terminator::Return {
        value: mir::Expr::unit(),
    };
    let mut function = mir::Function {
        inline_hint: false,
        debug_origin: Default::default(),
        gc_effect: mir::GcEffect::Managed,
        name: "branch".into(),
        params: vec![],
        return_ty: mir::Type::Unit,
        body,
    };
    let signature = lir::ScoopAbiSignature::new(
        vec![],
        lir::AbiReturn::UnitVoid,
        lir::CallingConvention::Cdecl,
    );
    let plan = |f: &mir::Function, needs: &[mir::LocalId]| {
        Plan::new(
            f,
            &signature,
            &HashSet::new(),
            &needs.iter().copied().collect(),
        )
    };
    let shared = plan(&function, &[]);
    assert_eq!(shared.root(first), result);
    assert_eq!(shared.root(second), result);
    assert!(shared.borrowed_results.contains(&result));
    assert!(!shared.fresh.contains(&result));
    for observed in [first, result] {
        assert_eq!(plan(&function, &[observed]).root(first), first);
    }

    // A handler that observes the old value, a second read of a branch
    // temporary, or an input that aliases the destination forbids forwarding.
    function.body.blocks[left].unwind = Some(end);
    assert_eq!(plan(&function, &[]).root(first), first);
    function.body.blocks[left].unwind = None;
    function.body.blocks[left]
        .statements
        .push(statement(mir::StatementKind::Expr(read(first))));
    assert_eq!(plan(&function, &[]).root(first), first);
    function.body.blocks[left].statements.pop();
    let mir::StatementKind::Call(mir::CallEffect::Value { call, .. }) =
        &mut function.body.blocks[left].statements[0].kind
    else {
        unreachable!()
    };
    call.args.push(read(result));
    assert_eq!(plan(&function, &[]).root(first), first);
}
