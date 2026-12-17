use super::*;
use lir::{AtomicCompareExchangeOrder as Order, AtomicCompareExchangeResult as ResultKind};
use mir::{AtomicOperation as Op, ExprKind as E, Type as M};
use scoop_identity::AtomicStorage;

#[test]
fn fetch_add_and_compare_exchange_keep_the_observed_value() {
    let mut b = Builder::new();
    let class = b.class("AtomicLong", None, &[], vec![], vec![]);
    b.classes[class].representation = mir::ClassRepresentation::Intrinsic(
        mir::IntrinsicClassRepresentation::Atomic(AtomicStorage::Long),
    );
    let mut locals = Arena::new();
    let slot = locals.alloc(local("atomic", M::Class(class)));
    let old = locals.alloc(local("old", LONG));
    let failed = locals.alloc(local("failed", LONG));
    let atomic = |operation| {
        expr(
            LONG,
            E::Atomic(Box::new(mir::AtomicExpression {
                kind: lir::AtomicValueKind::Long,
                object: local_expr(slot, M::Class(class)),
                operation,
            })),
        )
    };
    let run = b.user_fn_full(
        "run",
        vec![],
        INT,
        locals,
        vec![
            val_decl(
                slot,
                expr(
                    M::Class(class),
                    E::AtomicNew(Box::new(load(pointer(&LONG, 4096), None))),
                ),
            ),
            val_decl(
                old,
                atomic(Op::Rmw {
                    value: long_expr(1),
                    order: lir::AtomicMemoryOrder::SeqCst,
                    operation: lir::AtomicRmwOperation::Add,
                }),
            ),
            val_decl(
                failed,
                atomic(Op::CompareExchange {
                    expected: local_expr(old, LONG),
                    value: long_expr(99),
                    order: Order::SeqCst,
                    result: ResultKind::ObservedValue,
                }),
            ),
            expr_stmt(atomic(Op::CompareExchange {
                expected: local_expr(failed, LONG),
                value: load(pointer(&LONG, 4104), None),
                order: Order::SeqCst,
                result: ResultKind::ObservedValue,
            })),
        ],
    );
    let sum = integer_binary_expr(
        mir::IntegerKind::SIGNED_64,
        mir::IntegerBinaryOperator::Add,
        local_expr(old, LONG),
        atomic(Op::Load {
            order: lir::AtomicLoadOrder::Acquire,
        }),
    );
    returns(
        &mut b,
        run,
        mir::Expr::integer_conversion(
            mir::IntegerConversion::new(mir::IntegerKind::SIGNED_64, mir::IntegerKind::SIGNED_32),
            sum,
        ),
    );
    run_engines(&compile(b, run), include_str!("counter.js"));
}

#[test]
fn reference_compare_exchange_uses_identity() {
    let mut b = Builder::new();
    let item = b.class("Item", None, &[], vec![], vec![]);
    let kind = M::Class(item);
    let class = b.class("AtomicRef", None, &[], vec![], vec![]);
    b.classes[class].type_arguments.push(kind.clone());
    b.classes[class].representation = mir::ClassRepresentation::Intrinsic(
        mir::IntrinsicClassRepresentation::Atomic(AtomicStorage::Reference(kind.clone())),
    );
    let mut locals = Arena::new();
    let slot = locals.alloc(local("atomic", M::Class(class)));
    let a = locals.alloc(local("a", kind.clone()));
    let other = locals.alloc(local("other", kind.clone()));
    let create = || expr(kind.clone(), E::ClassAlloc { class_id: item });
    let compare = |expected| {
        expr(
            M::Boolean,
            E::Atomic(Box::new(mir::AtomicExpression {
                kind: lir::AtomicValueKind::Reference,
                object: local_expr(slot, M::Class(class)),
                operation: Op::CompareExchange {
                    expected: local_expr(expected, kind.clone()),
                    value: local_expr(other, kind.clone()),
                    order: Order::SeqCst,
                    result: ResultKind::Success,
                },
            })),
        )
    };
    let mut stmts = vec![
        val_decl(a, create()),
        val_decl(other, create()),
        val_decl(
            slot,
            expr(
                M::Class(class),
                E::AtomicNew(Box::new(local_expr(a, kind.clone()))),
            ),
        ),
    ];
    for (i, expected) in [other, a, a, other].into_iter().enumerate() {
        stmts.push(expr_stmt(store(
            pointer(&M::Boolean, 4096 + i as u64),
            None,
            compare(expected),
        )));
    }
    let run = b.user_fn_full("run", vec![], INT, locals, stmts);
    returns(&mut b, run, load(pointer(&INT, 4096), None));
    run_engines(
        &compile(b, run),
        r#"
        let {scoop_main}=new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;
        if(scoop_main()!==0x01000100)throw Error("incorrect reference CAS");
    "#,
    );
}
