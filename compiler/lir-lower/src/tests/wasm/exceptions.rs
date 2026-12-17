use super::*;
use mir::{ExprKind as E, Type as M};

#[test]
fn cross_function_rethrow_preserves_identity_and_restores_linear_stack() {
    let mut b = Builder::new();
    let throwable = b.class("Throwable", None, &[], vec![], vec![]);
    b.classes[throwable].modifier = mir::ClassModifier::Open;
    b.classes[throwable].representation =
        mir::ClassRepresentation::Intrinsic(mir::IntrinsicClassRepresentation::Throwable);
    let error = b.class("Error", Some(throwable), &[], vec![], vec![]);
    let other = b.class("Other", Some(throwable), &[], vec![], vec![]);
    let ty = M::Class(error);
    let mut locals = Arena::new();
    let ex = locals.alloc(local("ex", M::Any));
    let slot = locals.alloc(var("slot", LONG));
    let addr = expr(
        M::Ptr(Box::new(LONG)),
        E::AddressOf {
            purpose: mir::LocalAddressUse::Observable,
            local: slot,
            pointee: Box::new(LONG),
        },
    );
    let throw = b.user_fn_body(
        "throw",
        vec![param("ex", M::Any, ex)],
        M::Unit,
        body_with_terminator(
            locals,
            vec![
                val_decl(slot, long_expr(0)),
                expr_stmt(store(addr, None, long_expr(3))),
            ],
            mir::Terminator::Throw {
                exception: expr(
                    ty.clone(),
                    E::Retype {
                        operand: Box::new(local_expr(ex, M::Any)),
                        ty: Box::new(ty.clone()),
                    },
                ),
                unwind: None,
            },
        ),
    );
    let forward = |id, arg| {
        let mut call = user_call(id);
        call.args.push(arg);
        call_stmt(call)
    };
    let mut locals = Arena::new();
    let arg = locals.alloc(local("value", ty.clone()));
    let unmatched = locals.alloc(local("unmatched", M::Class(other)));
    let mut relay = single_catch_body(
        locals,
        unmatched,
        M::Class(other),
        vec![forward(
            throw,
            expr(
                M::Any,
                E::Retype {
                    operand: Box::new(local_expr(arg, ty.clone())),
                    ty: Box::new(M::Any),
                },
            ),
        )],
        None,
        vec![],
    );
    let next = cfg_block_named(&relay, "try.next.10");
    let mark = || pointer(&INT, 4096);
    let increment = integer_binary_expr(
        mir::IntegerKind::SIGNED_32,
        mir::IntegerBinaryOperator::Add,
        load(mark(), None),
        int_expr(1),
    );
    relay.blocks[next]
        .statements
        .push(expr_stmt(store(mark(), None, increment)));
    let relay = b.user_fn_body(
        "relay",
        vec![param("value", ty.clone(), arg)],
        M::Unit,
        relay,
    );

    let mut locals = Arena::new();
    let original = locals.alloc(local("original", ty.clone()));
    let caught = locals.alloc(local("caught", ty.clone()));
    let same = expr(
        M::Boolean,
        E::Binary {
            op: mir::BinOp::RefEq,
            lhs: Box::new(local_expr(original, ty.clone())),
            rhs: Box::new(local_expr(caught, ty.clone())),
        },
    );
    let mut wrapper = single_catch_body(
        locals,
        caught,
        ty.clone(),
        vec![forward(relay, local_expr(original, ty.clone()))],
        None,
        vec![expr_stmt(store(pointer(&M::Boolean, 4097), None, same))],
    );
    let finish = cfg_block_named(&wrapper, "try.end.7");
    wrapper.blocks[finish].terminator = mir::Terminator::Return {
        value: load(mark(), None),
    };
    wrapper.blocks[wrapper.entry].statements = vec![
        val_decl(original, expr(ty, E::ClassAlloc { class_id: error })),
        expr_stmt(store(mark(), None, int_expr(0))),
    ];
    let run = b.user_fn_body("run", vec![], INT, wrapper);
    run_engines(
        &compile(b, run),
        r#"
        let {scoop_main}=new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;
        for(let i=0;i<5000;++i){
           if(scoop_main()!==257)throw Error("wrong exception or cleanup count");
        }
    "#,
    );
}
