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
fn mutually_recursive_fields_share_only_their_own_type_group() {
    use mir::Type as M;
    let mut builder = Builder::new();
    let leaf = builder.class("Leaf", None, &[], vec![], vec![]);
    let left = builder.class(
        "Left",
        None,
        &[("right", M::Any), ("number", INT)],
        vec![],
        vec![],
    );
    let right = builder.class(
        "Right",
        None,
        &[("left", M::Class(left)), ("leaf", M::Class(leaf))],
        vec![],
        vec![],
    );
    let mir::ClassRepresentation::Declared(record) = &mut builder.classes[left].representation
    else {
        panic!("declared class")
    };
    record.fields[0].ty = M::Class(right);
    let run = builder.user_fn_full("run", vec![], INT, Arena::new(), vec![]);
    returns(&mut builder, run, get(create(left), 1, INT));
    let bytes = compile(builder, run);
    let mut groups = Vec::new();
    for payload in wasmparser::Parser::new(0).parse_all(&bytes) {
        if let wasmparser::Payload::TypeSection(section) = payload.unwrap() {
            for group in section {
                let count = group.unwrap().types().len();
                if count > 1 {
                    groups.push(count);
                }
            }
        }
    }
    assert_eq!(groups, [2]);
    run_engines(
        &bytes,
        r#"
        const {scoop_main}=new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;
        if (scoop_main() !== 0) throw Error("default field of recursive object");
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

#[test]
fn virtual_override_and_inherited_interface_slot_use_the_concrete_receiver() {
    use mir::{CallTarget, Type as M};
    let mut b = Builder::new();
    let root = b.interface("Root", &["read"]);
    let left = b.interface("Left", &[]);
    let right = b.interface("Right", &[]);
    let diamond = b.interface("Diamond", &[]);
    b.interfaces[left].parents.push(root);
    b.interfaces[right].parents.push(root);
    b.interfaces[diamond].parents = vec![left, right];
    let base = b.class("Base", None, &[], vec![], vec![]);
    b.classes[base].modifier = mir::ClassModifier::Open;
    let child = b.class("Child", Some(base), &[("number", INT)], vec![], vec![]);
    let mut method = |name: &str, ty: M, value: Option<mir::Expr>| {
        let mut locals = Arena::new();
        let this = locals.alloc(local("this", ty.clone()));
        let result = value.unwrap_or_else(|| get(local_expr(this, ty.clone()), 0, INT));
        let id = b.user_fn_full(name, vec![param("this", ty, this)], INT, locals, vec![]);
        returns(&mut b, id, result);
        id
    };
    let original = method("base", M::Class(base), Some(int_expr(2)));
    let actual = method("override", M::Class(child), None);
    let default = method("defaultRead", M::Interface(root), Some(int_expr(5)));
    // A method whose arguments contain Any makes the erased receiver explicit.
    let _helper = method("unused", M::Any, Some(int_expr(99)));
    b.classes[base]
        .vtable
        .push(mir::TableSlot::Function(original));
    b.classes[child]
        .vtable
        .push(mir::TableSlot::Function(actual));
    for interface in [root, left, right, diamond] {
        b.classes[child].interfaces.push(interface);
        let slots = if interface == root {
            vec![mir::TableSlot::Function(default)]
        } else {
            vec![]
        };
        b.classes[child]
            .itables
            .push(mir::ItableRecord { interface, slots });
    }
    let mut locals = Arena::new();
    let obj = locals.alloc(local("x", M::Class(child)));
    let a = locals.alloc(local("a", INT));
    let bval = locals.alloc(local("b", INT));
    let x = || local_expr(obj, M::Class(child));
    let call = |target| mir::Call {
        profile: None,
        target,
        args: vec![],
    };
    let virt = CallTarget::Virtual {
        slot: 0,
        callee: mir::DispatchCallee::User(original),
        receiver: Box::new(retype(x(), M::Class(base))),
    };
    let iface = CallTarget::Interface {
        interface: root,
        slot: 0,
        callee: mir::DispatchCallee::User(default),
        receiver: Box::new(retype(
            retype(x(), M::Interface(diamond)),
            M::Interface(root),
        )),
    };
    let run = b.user_fn_full(
        "run",
        vec![],
        INT,
        locals,
        vec![
            val_decl(obj, create(child)),
            stmt(mir::StatementKind::FieldSet {
                object: x(),
                index: 0,
                value: load(pointer(&INT, 4096), None),
            }),
            call_value(a, call(virt)),
            call_value(bval, call(iface)),
        ],
    );
    returns(
        &mut b,
        run,
        integer_binary_expr(
            mir::IntegerKind::SIGNED_32,
            mir::IntegerBinaryOperator::Add,
            local_expr(a, INT),
            local_expr(bval, INT),
        ),
    );
    let bytes = compile(b, run);
    let mut methods = 0;
    for payload in wasmparser::Parser::new(0).parse_all(&bytes) {
        if let wasmparser::Payload::CodeSectionEntry(body) = payload.unwrap() {
            for op in body.get_operators_reader().unwrap() {
                if matches!(op.unwrap(), wasmparser::Operator::CallRef { .. }) {
                    methods += 1;
                }
            }
        }
    }
    assert_eq!(methods, 2);
    run_engines(
        &bytes,
        r#"
        let {scoop_main,memory}=new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;
        new DataView(memory.buffer).setInt32(4096,37,true);
        if(scoop_main()!==42) throw Error("virtual override or inherited default");
    "#,
    );
}

#[test]
fn nested_fields_share_the_component_order_of_packed_columns_and_record_lanes() {
    use lir::wasm::{
        ByteRecord, Column, HeapRef, HeapTypeId, LinearLayout, columns, components, field_start,
    };
    use lir::{LirType as T, StoragePlacementPolicyV1 as Policy};
    let data = scoop_target_data::WASM32_GC.layout;
    let policy = Policy::CLayout(lir::LirCLayoutContract {
        aligned: lir::LirCLayoutValue::Natural,
        packed: lir::LirCLayoutValue::A1,
    });
    let record = |bytes| ByteRecord::declared(data, vec![T::I8; bytes], policy).unwrap();
    let reference = HeapRef {
        heap: HeapTypeId::from_raw(0.into()),
        nullable: true,
    };
    let ty = T::Aggregate(vec![
        T::Aggregate(vec![T::I8, T::I16]),
        T::Aggregate(vec![]),
        record(3),
        record(5),
        T::EngineRef(reference),
    ]);
    assert!(LinearLayout::project(data, &ty).unwrap().is_none());
    assert_eq!(
        columns(data, &ty).unwrap(),
        [
            Column::Byte,
            Column::Short,
            Column::Value(Component::I32),
            Column::Value(Component::I64),
            Column::Value(Component::Ref(reference)),
        ]
    );
    assert_eq!(
        components(data, &ty).unwrap(),
        [
            Component::I32,
            Component::I32,
            Component::I32,
            Component::I64,
            Component::Ref(reference),
        ]
    );
    for (index, start) in [0, 2, 2, 3, 4].into_iter().enumerate() {
        assert_eq!(field_start(data, &ty, index), Ok(start));
    }
    assert!(field_start(data, &ty, 5).is_err());
}

#[test]
fn empty_product_call_preserves_its_result_type_and_observable_store() {
    use lir::{Instruction, LirType as T, wasm::Operation};
    use mir::{ExprKind as E, Type as M};
    let mut b = Builder::new();
    let product = b.strukt("Token", &[("nothing", M::Unit)]);
    let ty = M::Struct(product);
    let address = || pointer(&INT, 4096);
    let make = b.user_fn_full(
        "make",
        vec![],
        ty.clone(),
        Arena::new(),
        vec![expr_stmt(store(address(), None, int_expr(42)))],
    );
    returns(
        &mut b,
        make,
        expr(
            ty.clone(),
            E::StructInit {
                struct_id: product,
                args: vec![expr(M::Unit, E::UnitLiteral)],
            },
        ),
    );
    let mut locals = Arena::new();
    let token = locals.alloc(local("token", ty));
    let run = b.user_fn_full(
        "run",
        vec![],
        INT,
        locals,
        vec![call_value(token, user_call(make))],
    );
    returns(&mut b, run, load(address(), None));
    let input = seal_strong_input(b.finish(run));
    let output = lower_wasm(&input);
    let id = body(&input, run);
    let caller = output
        .module()
        .functions
        .iter()
        .find(|f| f.execution.body == id)
        .unwrap();
    let result = caller
        .blocks
        .values()
        .flat_map(|b| b.instructions.iter())
        .find_map(|i| match i {
            Instruction::Wasm(Operation::Call { out, .. }) => Some(&caller.temps[*out].ty),
            _ => None,
        })
        .unwrap();
    assert_eq!(*result, T::Aggregate(vec![T::Aggregate(vec![])]));
    let members = codegen::emit(&output).unwrap();
    let bytes = codegen::assemble(&[members], entry(id)).unwrap().module;
    wasmparser::Validator::new().validate_all(&bytes).unwrap();
    run_engines(
        &bytes,
        r#"
        let {scoop_main}=new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;
        if(scoop_main()!==42)throw Error("lost zero-width call");
    "#,
    );
}
