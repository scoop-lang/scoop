use super::*;

fn identity(ty: mir::Type, copies: usize) -> lir::Module {
    let mut builder = Builder::new();
    let mut locals = Arena::new();
    let value = locals.alloc(local("value", ty.clone()));
    let parameters = vec![mir::Param {
        name: "value".into(),
        ty: ty.clone(),
        local: value,
    }];
    let statements = (0..copies)
        .map(|i| {
            let copy = locals.alloc(local(&format!("copy{i}"), ty.clone()));
            val_decl(copy, local_expr(value, ty.clone()))
        })
        .collect();
    let mut blocks = Arena::new();
    let entry = cfg_block(&mut blocks, "entry");
    let returned = cfg_block(&mut blocks, "inline.cont");
    let inlined = cfg_block(&mut blocks, "inline.entry");
    set_cfg_block(
        &mut blocks,
        entry,
        Vec::new(),
        mir::Terminator::Goto(inlined),
        None,
    );
    set_cfg_block(
        &mut blocks,
        inlined,
        Vec::new(),
        mir::Terminator::Goto(returned),
        None,
    );
    set_cfg_block(
        &mut blocks,
        returned,
        statements,
        mir::Terminator::Return {
            value: local_expr(value, ty.clone()),
        },
        None,
    );
    let function = builder.user_fn_body(
        "identity",
        parameters,
        ty,
        mir::Body {
            profile_entry: None,
            exception_states: Default::default(),
            locals,
            blocks,
            entry,
            loop_header_polls: Vec::new(),
        },
    );
    lower(builder.finish(function))
}

fn entry_poll(function: &lir::Function) -> &lir::ManagedPollSite {
    let lir::Instruction::ManagedPoll { site } = &function.blocks[function.entry].instructions[0]
    else {
        panic!("this function requires an entry poll");
    };
    site
}

#[test]
fn bounded_leaves_omit_polls_without_changing_their_managed_effect() {
    for ty in [
        mir::Type::String,
        mir::Type::Tuple(vec![mir::Type::String; 2]),
    ] {
        let module = identity(ty, 0);
        let function = &module.functions[0];
        assert_eq!(function.gc_effect, lir::GcEffect::Managed);
        assert!(function.execution.safepoints.is_empty());
        assert!(function.blocks.values().all(|block| {
            block
                .instructions
                .iter()
                .all(|instruction| !matches!(instruction, lir::Instruction::ManagedPoll { .. }))
        }));
        lir::CanonicalLirFoundation::from_module(&module).unwrap();
    }
}

#[test]
fn large_copies_and_long_bodies_retain_full_polls() {
    for module in [
        identity(mir::Type::Tuple(vec![mir::Type::String; 9]), 1),
        identity(mir::Type::String, 65),
        lower(hello_world()),
    ] {
        assert_eq!(
            entry_poll(&module.functions[0]).kind,
            lir::ManagedPollKind::Full
        );
    }
}

#[test]
fn coalescing_requires_bounded_scalar_initialization_and_an_unconditional_header() {
    for (copies, bypass, call, entry_poll_expected) in [
        (63, false, false, false),
        (64, false, false, true),
        (0, true, false, true),
        (0, false, true, true),
    ] {
        let mut builder = Builder::new();
        let mut locals = Arena::new();
        let flag = locals.alloc(local("flag", mir::Type::Boolean));
        let param = mir::Param {
            name: "flag".into(),
            ty: mir::Type::Boolean,
            local: flag,
        };
        let mut init = Vec::new();
        for _ in 0..copies {
            let slot = locals.alloc(local("copy", mir::Type::Boolean));
            init.push(val_decl(slot, local_expr(flag, mir::Type::Boolean)));
        }
        if call {
            let callee =
                builder.managed_scoop_extern("visit", "test_visit", vec![], mir::Type::Unit);
            init.push(call_stmt(extern_call(callee, vec![])));
        }
        let mut blocks = Arena::new();
        let entry = cfg_block(&mut blocks, "entry");
        let header = cfg_block(&mut blocks, "header");
        let exit = cfg_block(&mut blocks, "exit");
        let branch = || mir::Terminator::Branch {
            profile: None,
            weights: None,
            cond: local_expr(flag, mir::Type::Boolean),
            then_block: header,
            else_block: exit,
        };
        let enter = if bypass {
            branch()
        } else {
            mir::Terminator::Goto(header)
        };
        set_cfg_block(&mut blocks, entry, init, enter, None);
        set_cfg_block(&mut blocks, header, vec![], branch(), None);
        set_cfg_block(
            &mut blocks,
            exit,
            vec![],
            mir::Terminator::Return {
                value: mir::Expr::unit(),
            },
            None,
        );
        let function = builder.user_fn_body(
            "work",
            vec![param],
            mir::Type::Unit,
            mir::Body {
                profile_entry: None,
                exception_states: Default::default(),
                locals,
                blocks,
                entry,
                loop_header_polls: vec![mir::LoopHeaderPollTarget::new(header)],
            },
        );
        let module = lower(builder.finish(function));
        let function = &module.functions[0];
        for block in function.blocks.values() {
            let polled = matches!(
                block.instructions.first(),
                Some(lir::Instruction::ManagedPoll { .. })
            );
            assert_eq!(
                polled,
                block.name == "header" || (block.name == "entry" && entry_poll_expected)
            );
        }
    }
}
