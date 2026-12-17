use super::*;

fn get(receiver: mir::Expr, index: u32, ty: mir::Type) -> mir::Expr {
    expr(
        ty,
        mir::ExprKind::FieldAccess {
            receiver: Box::new(receiver),
            index,
        },
    )
}

fn create(class_id: mir::ClassId) -> mir::Expr {
    expr(
        mir::Type::Class(class_id),
        mir::ExprKind::ClassAlloc { class_id },
    )
}

#[test]
fn multi_value_arguments_and_results_keep_component_snapshots() {
    let mut builder = Builder::new();
    let counter = builder.class("Counter", None, &[("count", LONG)], vec![], vec![]);
    let object = mir::Type::Class(counter);
    let entry = builder.strukt("Entry", &[("amount", LONG), ("object", object.clone())]);
    let record = mir::Type::Struct(entry);
    let container = builder.class(
        "Container",
        None,
        &[("entry", record.clone()), ("last", INT)],
        vec![],
        vec![],
    );
    let container_type = mir::Type::Class(container);
    let byte = mir::Type::Integer(mir::IntegerKind::UNSIGNED_8);
    let mut locals = Arena::new();
    let params = [
        ("entry", record.clone()),
        ("ptr", mir::Type::Ptr(Box::new(byte.clone()))),
        ("unit", mir::Type::Unit),
    ]
    .into_iter()
    .map(|(name, ty)| mir::Param {
        name: name.to_owned(),
        local: locals.alloc(local(name, ty.clone())),
        ty,
    })
    .collect::<Vec<_>>();
    let input = local_expr(params[0].local, record.clone());
    let copy = builder.user_fn_full("copy", params, record.clone(), locals, vec![]);
    returns(&mut builder, copy, input);
    let mut locals = Arena::new();
    let source = locals.alloc(local("box", container_type.clone()));
    let result = locals.alloc(local("result", record.clone()));
    let source_expr = || local_expr(source, container_type.clone());
    let stored = |value| {
        stmt(mir::StatementKind::FieldSet {
            object: source_expr(),
            index: 0,
            value: expr(
                record.clone(),
                mir::ExprKind::StructInit {
                    struct_id: entry,
                    args: vec![value, create(counter)],
                },
            ),
        })
    };
    let mut call = user_call(copy);
    call.args = vec![
        get(source_expr(), 0, record.clone()),
        pointer(&byte, 4104),
        expr(mir::Type::Unit, mir::ExprKind::UnitLiteral),
    ];
    let returned = || local_expr(result, record.clone());
    let run = builder.user_fn_full(
        "run",
        vec![],
        INT,
        locals,
        vec![
            val_decl(source, create(container)),
            stored(load(pointer(&LONG, 4096), None)),
            call_value(result, call),
            stored(long_expr(99)),
            stmt(mir::StatementKind::FieldSet {
                object: get(returned(), 1, object.clone()),
                index: 0,
                value: load(pointer(&LONG, 4104), None),
            }),
        ],
    );
    let total = integer_binary_expr(
        mir::IntegerKind::SIGNED_64,
        mir::IntegerBinaryOperator::Add,
        get(returned(), 0, LONG),
        get(get(returned(), 1, object), 0, LONG),
    );
    returns(
        &mut builder,
        run,
        mir::Expr::integer_conversion(
            mir::IntegerConversion::new(mir::IntegerKind::SIGNED_64, mir::IntegerKind::SIGNED_32),
            total,
        ),
    );
    run_engines(&compile(builder, run), include_str!("counter.js"));
}

#[test]
fn only_inner_option_consumes_the_null_niche() {
    let mut builder = Builder::new();
    let class = builder.class("Counter", None, &[], vec![], vec![]);
    let object = mir::Type::Class(class);
    let inner = builder.option_enum("Inner", object.clone());
    let option = mir::Type::Enum(inner, vec![object]);
    let outer = builder.option_enum("Outer", option.clone());
    let variant = |id, index| mir::MirVariantRef::new(&builder.enums, id, index).unwrap();
    let wrap = |id, index, fields| {
        expr(
            mir::Type::Enum(id, builder.enums[id].type_arguments.clone()),
            mir::ExprKind::VariantConstruct {
                variant: variant(id, index),
                fields,
            },
        )
    };
    let some_none = || wrap(outer, 0, vec![wrap(inner, 1, vec![])]);
    let first = mir::MirVariantFieldRef::new(&builder.enums, variant(outer, 0), 0).unwrap();
    let extract = |value| mir::Expr::variant_payload_project(&builder.enums, value, first).unwrap();
    let cases = [
        (some_none(), variant(outer, 0)),
        (extract(some_none()), variant(inner, 1)),
        (wrap(outer, 1, vec![]), variant(outer, 1)),
        (
            extract(wrap(outer, 0, vec![wrap(inner, 0, vec![create(class)])])),
            variant(inner, 0),
        ),
    ];
    let stores = cases
        .into_iter()
        .enumerate()
        .map(|(i, (value, v))| {
            let test = mir::Expr::variant_test(&builder.enums, value, v).unwrap();
            expr_stmt(store(
                pointer(&mir::Type::Boolean, 4096 + i as u64),
                None,
                test,
            ))
        })
        .collect();
    let run = builder.user_fn_full("run", vec![], INT, Arena::new(), stores);
    returns(&mut builder, run, load(pointer(&INT, 4096), None));
    run_engines(
        &compile(builder, run),
        r#"
        let {scoop_main}=new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;
        if(scoop_main()!==0x01010101) throw Error("invalid nested option");
    "#,
    );
}

fn retype(value: mir::Expr, ty: mir::Type) -> mir::Expr {
    expr(
        ty.clone(),
        mir::ExprKind::Retype {
            operand: Box::new(value),
            ty: Box::new(ty),
        },
    )
}

#[test]
fn checks_exact_type_and_compares_objects_through_marker_views() {
    use mir::Type as M;
    let mut builder = Builder::new();
    let marker = builder.interface("Marker", &[]);
    let base = builder.class("Base", None, &[], vec![], vec![]);
    builder.classes[base].modifier = mir::ClassModifier::Open;
    let child = builder.class(
        "Child",
        Some(base),
        &[],
        vec![],
        vec![mir::ItableRecord {
            interface: marker,
            slots: vec![],
        }],
    );
    builder.classes[child].interfaces.push(marker);
    let other = builder.class("Other", Some(base), &[], vec![], vec![]);
    let mut locals = Arena::new();
    let param = locals.alloc(local("x", M::Any));
    let id = builder.user_fn_full(
        "erase",
        vec![mir::Param {
            name: "x".into(),
            local: param,
            ty: M::Any,
        }],
        M::Any,
        locals,
        vec![],
    );
    returns(&mut builder, id, local_expr(param, M::Any));
    let mut locals = Arena::new();
    let slot = locals.alloc(local("object", M::Any));
    let object = || local_expr(slot, M::Any);
    let view = || retype(object(), M::Interface(marker));
    let mut call = user_call(id);
    call.args.push(retype(create(child), M::Any));
    let check = |ty| {
        expr(
            M::Boolean,
            mir::ExprKind::IsInstance {
                operand: Box::new(object()),
                check_ty: Box::new(ty),
            },
        )
    };
    let identity = expr(
        M::Boolean,
        mir::ExprKind::Binary {
            op: mir::BinOp::RefEq,
            lhs: Box::new(view()),
            rhs: Box::new(view()),
        },
    );
    let mut stmts = vec![call_value(slot, call)];
    for (i, value) in [
        check(M::Class(base)),
        check(M::Interface(marker)),
        check(M::Class(other)),
        identity,
    ]
    .into_iter()
    .enumerate()
    {
        stmts.push(expr_stmt(store(
            pointer(&M::Boolean, 4096 + i as u64),
            None,
            value,
        )));
    }
    let run = builder.user_fn_full("run", vec![], INT, locals, stmts);
    returns(&mut builder, run, load(pointer(&INT, 4096), None));
    run_engines(
        &compile(builder, run),
        r#"
       let {scoop_main}=new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;
       if(scoop_main()!==0x01000101) throw Error("nominal type check or marker identity");
    "#,
    );
}

#[test]
fn reencodes_call_indices_across_the_leb_width_boundary() {
    let mut builder = Builder::new();
    let mut last = builder.user_fn_full("first", vec![], INT, Arena::new(), vec![]);
    returns(&mut builder, last, load(pointer(&INT, 4096), None));
    for i in 1..=130 {
        let mut locals = Arena::new();
        let prev = locals.alloc(local("value", INT));
        let next = builder.user_fn_full(
            &format!("increment{i}"),
            vec![],
            INT,
            locals,
            vec![call_value(prev, user_call(last))],
        );
        returns(
            &mut builder,
            next,
            integer_binary_expr(
                mir::IntegerKind::SIGNED_32,
                mir::IntegerBinaryOperator::Add,
                local_expr(prev, INT),
                int_expr(1),
            ),
        );
        last = next;
    }
    run_engines(
        &compile(builder, last),
        r#"
       let {scoop_main,memory}=new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;
       new DataView(memory.buffer).setInt32(4096,12,true);
       if(scoop_main()!==142) throw Error("incorrect call after relocation");
    "#,
    );
}
