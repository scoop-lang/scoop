use super::*;
use mir::{ExprKind as E, InitializationOutcome as Outcome, RuntimeFn as R, Type as M};

#[test]
fn cycle_path_and_failed_unit_keep_the_original_object() {
    let mut b = Builder::new();
    let expected = b.string("initialization cycle: top-level:value -> top-level:value");
    let main = b.main(Arena::new(), vec![]);
    let mut locals = Arena::new();
    let outcome = mir::MachineScalarKind::InitializationOutcome;
    let ty = M::MachineScalar(outcome);
    let first = locals.alloc(local("first", ty.clone()));
    let cycle = locals.alloc(local("cycle", ty.clone()));
    let failed = locals.alloc(local("failed", ty.clone()));
    let path = locals.alloc(local("path", M::String));
    let cmp = locals.alloc(local("cmp", LONG));
    let restored = locals.alloc(local("restored", M::Any));
    let address = || {
        expr(
            M::Ptr(Box::new(M::Unit)),
            E::InitializationUnitAddress(mir::InitializationUnitId::from_raw(0u32.into())),
        )
    };
    let enter = |id| call_value(id, runtime_call(R::InitializationEnter, vec![address()]));
    let check = |id, expected, at| {
        expr_stmt(store(
            pointer(&M::Boolean, at),
            None,
            expr(
                M::Boolean,
                E::Binary {
                    op: mir::BinOp::MachineEq(outcome),
                    lhs: Box::new(local_expr(id, ty.clone())),
                    rhs: Box::new(expr(
                        ty.clone(),
                        E::MachineScalarLiteral(mir::MachineScalarValue::InitializationOutcome(
                            expected,
                        )),
                    )),
                },
            ),
        ))
    };
    let object = || {
        expr(
            M::Any,
            E::Retype {
                operand: Box::new(local_expr(path, M::String)),
                ty: Box::new(M::Any),
            },
        )
    };
    let run = b.user_fn_full(
        "run",
        vec![],
        INT,
        locals,
        vec![
            enter(first),
            check(first, Outcome::RunInitializer, 4096),
            enter(cycle),
            check(cycle, Outcome::Cycle, 4097),
            call_value(
                path,
                runtime_call(R::InitializationCycleMessage, vec![address()]),
            ),
            call_value(
                cmp,
                runtime_call(
                    R::StringCompare,
                    vec![local_expr(path, M::String), string_expr(expected)],
                ),
            ),
            expr_stmt(store(pointer(&LONG, 4104), None, local_expr(cmp, LONG))),
            call_stmt(runtime_call(
                R::InitializationFail,
                vec![address(), object()],
            )),
            enter(failed),
            check(failed, Outcome::Failed, 4098),
            call_value(
                restored,
                runtime_call(R::InitializationFailure, vec![address()]),
            ),
            expr_stmt(store(
                pointer(&M::Boolean, 4099),
                None,
                expr(
                    M::Boolean,
                    E::Binary {
                        op: mir::BinOp::RefEq,
                        lhs: Box::new(object()),
                        rhs: Box::new(local_expr(restored, M::Any)),
                    },
                ),
            )),
        ],
    );
    returns(&mut b, run, load(pointer(&INT, 4096), None));
    let mut module = b.finish(run);
    let unit = super::super::initialization::add_unit(&mut module, main);
    let ensure = module.initialization_units[unit].ensure;
    let body = &mut module.functions[ensure].body;
    body.blocks[body.entry].statements.push(expr_stmt(store(
        pointer(&INT, 4112),
        None,
        int_expr(42),
    )));
    body.blocks[body.entry].terminator = mir::Terminator::Return {
        value: expr(M::Unit, E::UnitLiteral),
    };
    run_engines(
        &compile_module(module, run),
        r#"
        let m=new WebAssembly.Module(bytes);
        for(let i=0;i<2;i++){
            let {scoop_main,memory}=new WebAssembly.Instance(m).exports;
            if(scoop_main()!==0x1010101 || new DataView(memory.buffer).getBigInt64(4104,true)!==0n)throw Error("initialization mismatch");
            if(new DataView(memory.buffer).getInt32(4112,true)!==42)throw Error("eager not executed");
        }
    "#,
    );
}

#[test]
fn static_counter_is_initialized_once_per_instance() {
    let mut b = Builder::new();
    let global = mir::GlobalId::from_raw(0u32.into());
    let read = || expr(INT, E::GlobalRead(global));
    let run = b.user_fn_full(
        "run",
        vec![],
        INT,
        Arena::new(),
        vec![stmt(mir::StatementKind::GlobalAssign {
            global,
            value: integer_binary_expr(
                mir::IntegerKind::SIGNED_32,
                mir::IntegerBinaryOperator::Add,
                read(),
                int_expr(1),
            ),
        })],
    );
    returns(&mut b, run, read());
    let mut module = b.finish(run);
    assert_eq!(
        global,
        module.globals.alloc(mir::Global {
            debug_origin: Default::default(),
            name: "counter".into(),
            storage_owner: mir::StaticStorageOwner::PropertyBacking(property_owner("counter")),
            ty: INT,
            mutable: true,
            storage: mir::GlobalStorage::Managed {
                initial_state: mir::MirStaticInitialState::EncodedStaticValue {
                    payload: mir::MirConstantImage::Integer(
                        mir::MirIntegerConstant::from_raw_bits(mir::IntegerKind::SIGNED_32, 41)
                            .unwrap()
                    )
                }
            }
        })
    );
    run_engines(
        &compile_module(module, run),
        r#"
        let m=new WebAssembly.Module(bytes);
        let first=new WebAssembly.Instance(m).exports;
        let second=new WebAssembly.Instance(m).exports;
        if(first.scoop_main()!==42||first.scoop_main()!==43||second.scoop_main()!==42)throw Error("global sharing");
    "#,
    );
}
