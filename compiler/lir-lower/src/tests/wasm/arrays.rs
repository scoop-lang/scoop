use super::*;
use mir::{ExprKind as E, Type as M};

#[test]
fn copied_elements_keep_references_and_independent_partial_stores() {
    let mut b = Builder::new();
    let counter = b.class("Counter", None, &[("count", LONG)], vec![], vec![]);
    let object = M::Class(counter);
    let read = read_count(&mut b, object.clone());
    let entry = b.strukt("Entry", &[("item", object.clone()), ("amount", LONG)]);
    let ty = M::Struct(entry);
    let M::Class(a) = b.array("Array<Entry>", ty.clone()) else {
        unreachable!()
    };
    let M::Class(m) = b.mutable_array("MutableArray<Entry>", ty.clone()) else {
        unreachable!()
    };
    let mut locals = Arena::new();
    let item = locals.alloc(local("item", object.clone()));
    let src = locals.alloc(local("src", M::Class(a)));
    let dst = locals.alloc(local("dst", M::Class(m)));
    let final_array = locals.alloc(local("joined", M::Class(a)));
    let result = locals.alloc(local("value", LONG));
    let obj = || local_expr(item, object.clone());
    let array = |id, class| local_expr(id, M::Class(class));
    let value = || {
        expr(
            ty.clone(),
            E::StructInit {
                struct_id: entry,
                args: vec![obj(), long_expr(0)],
            },
        )
    };
    let at = |i| {
        expr(
            ty.clone(),
            E::ArrayGet {
                array_type: a,
                array: Box::new(array(final_array, a)),
                index: Box::new(long_expr(i)),
            },
        )
    };
    let field = |i, n, ty| {
        expr(
            ty,
            E::FieldAccess {
                receiver: Box::new(at(i)),
                index: n,
            },
        )
    };
    let mut call = user_call(read);
    call.args.push(field(1, 0, object.clone()));
    let run = b.user_fn_full(
        "run",
        vec![],
        INT,
        locals,
        vec![
            val_decl(
                item,
                expr(object.clone(), E::ClassAlloc { class_id: counter }),
            ),
            stmt(mir::StatementKind::FieldSet {
                object: obj(),
                index: 0,
                value: load(pointer(&LONG, 4096), None),
            }),
            val_decl(
                src,
                expr(
                    M::Class(a),
                    E::ArrayLiteral {
                        array_type: a,
                        elements: vec![value()],
                    },
                ),
            ),
            val_decl(
                dst,
                expr(
                    M::Class(m),
                    E::ArrayClone {
                        source_type: a,
                        target_type: m,
                        operand: Box::new(array(src, a)),
                    },
                ),
            ),
            stmt(mir::StatementKind::ArraySet {
                array_type: m,
                array: array(dst, m),
                index: long_expr(0),
                field: Some(1),
                value: load(pointer(&LONG, 4104), None),
            }),
            val_decl(
                final_array,
                expr(
                    M::Class(a),
                    E::ArrayAssembly {
                        array_type: a,
                        parts: vec![
                            mir::ArrayAssemblyPart::Element(value()),
                            mir::ArrayAssemblyPart::CopyArray(array(dst, m)),
                            mir::ArrayAssemblyPart::CopyArray(array(src, a)),
                        ],
                    },
                ),
            ),
            stmt(mir::StatementKind::ArraySet {
                array_type: m,
                array: array(dst, m),
                index: long_expr(0),
                field: None,
                value: value(),
            }),
            call_value(result, call),
        ],
    );
    let add = |x, y| {
        integer_binary_expr(
            mir::IntegerKind::SIGNED_64,
            mir::IntegerBinaryOperator::Add,
            x,
            y,
        )
    };
    let sum = add(
        add(local_expr(result, LONG), field(1, 1, LONG)),
        field(2, 1, LONG),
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
fn only_physical_columns_limit_the_number_of_elements_to_u32() {
    for zst in [true, false] {
        let mut b = Builder::new();
        let element = if zst {
            M::Unit
        } else {
            M::Integer(mir::IntegerKind::UNSIGNED_8)
        };
        let M::Class(a) = b.mutable_array("Bytes", element.clone()) else {
            unreachable!()
        };
        let mut locals = Arena::new();
        let slot = locals.alloc(local("array", M::Class(a)));
        let array = || local_expr(slot, M::Class(a));
        let mut statements = vec![val_decl(
            slot,
            expr(
                M::Class(a),
                E::ArrayAllocate {
                    array_type: a,
                    count: Box::new(load(pointer(&LONG, 4096), None)),
                },
            ),
        )];
        let output = if zst {
            expr(
                LONG,
                E::ArrayLen {
                    array_type: a,
                    operand: Box::new(array()),
                },
            )
        } else {
            statements.push(stmt(mir::StatementKind::ArraySet {
                array_type: a,
                array: array(),
                index: long_expr(0),
                field: None,
                value: load(pointer(&element, 4104), None),
            }));
            mir::Expr::integer_conversion(
                mir::IntegerConversion::new(
                    mir::IntegerKind::UNSIGNED_8,
                    mir::IntegerKind::SIGNED_64,
                ),
                expr(
                    element,
                    E::ArrayGet {
                        array_type: a,
                        array: Box::new(array()),
                        index: Box::new(long_expr(0)),
                    },
                ),
            )
        };
        statements.push(expr_stmt(store(pointer(&LONG, 4112), None, output)));
        let run = b.user_fn_full("run", vec![], INT, locals, statements);
        returns(&mut b, run, int_expr(0));
        run_engines(
            &compile(b, run),
            &format!(
                r#"
            let {{scoop_main,memory}}=new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;
            let m=new DataView(memory.buffer);
            m.setBigInt64(4096,4294967297n,true);
            if({zst}){{
                scoop_main();
                if(m.getBigInt64(4112,true)!==4294967297n) throw Error("ZST length");
            }}else{{
                try{{scoop_main(); throw Error("truncated array count")}}catch(e){{if(!(e instanceof WebAssembly.RuntimeError))throw e;}}
                m.setBigInt64(4096,2n,true);m.setUint8(4104,255);
                scoop_main();
                if(m.getBigInt64(4112,true)!==255n)throw Error("packed byte");
            }}
        "#
            ),
        );
    }
}
