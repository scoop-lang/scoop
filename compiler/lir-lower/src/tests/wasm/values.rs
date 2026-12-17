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
