use super::*;
use mir::IntegerKind as K;

#[test]
fn floating_remainder_order_and_saturating_conversion() {
    for kind in [mir::FloatKind::F32, mir::FloatKind::F64] {
        let mut builder = Builder::new();
        let ty = mir::Type::Struct(builder.structs.alloc(mir::StructDef {
            name: kind.canonical_name().into(),
            type_arguments: vec![],
            gc_free: true,
            representation: mir::StructRepresentation::Intrinsic(
                mir::IntrinsicStructRepresentation::Float(kind),
            ),
        }));
        let read = |at| load(pointer(&ty, at), None);
        let write = |at, v: mir::Expr| expr_stmt(store(pointer(&v.ty, at), None, v));
        let binary = |output, operation| {
            expr(
                output,
                mir::ExprKind::FloatBinary {
                    kind,
                    operation,
                    lhs: Box::new(read(4096)),
                    rhs: Box::new(read(4104)),
                },
            )
        };
        let sat = |target| {
            expr(
                mir::Type::Integer(target),
                mir::ExprKind::FloatConversion {
                    conversion: mir::MirFloatConversion::ToInteger {
                        source: kind,
                        target,
                    },
                    operand: Box::new(read(4096)),
                },
            )
        };
        let run = builder.user_fn_full(
            "run",
            vec![],
            INT,
            Arena::new(),
            vec![
                write(
                    4112,
                    binary(ty.clone(), mir::FloatBinaryOperator::Remainder),
                ),
                write(4120, sat(K::SIGNED_8)),
                write(4121, sat(K::UNSIGNED_8)),
                write(
                    4122,
                    binary(mir::Type::Boolean, mir::FloatBinaryOperator::Equal),
                ),
            ],
        );
        returns(
            &mut builder,
            run,
            mir::Expr::integer_conversion(
                mir::IntegerConversion::new(K::SIGNED_64, K::SIGNED_32),
                binary(LONG, mir::FloatBinaryOperator::CompareTo),
            ),
        );
        let bytes = compile(builder, run);
        run_engines(
            &bytes,
            &include_str!("numeric.js").replace("WIDTH", &kind.bits().to_string()),
        );
    }
}

#[test]
fn identical_byte_carriers_retain_their_signedness_across_calls() {
    let mut builder = Builder::new();
    let mut locals = Arena::new();
    let mut statements = vec![];
    for (n, kind) in [K::SIGNED_8, K::UNSIGNED_8].into_iter().enumerate() {
        let ty = mir::Type::Integer(kind);
        let mut params = Arena::new();
        let arg = params.alloc(local("n", ty.clone()));
        let callee = builder.user_fn_full(
            &format!("widen{n}"),
            vec![mir::Param {
                name: "n".into(),
                ty: ty.clone(),
                local: arg,
            }],
            INT,
            params,
            vec![],
        );
        returns(
            &mut builder,
            callee,
            mir::Expr::integer_conversion(
                mir::IntegerConversion::new(kind, K::SIGNED_32),
                local_expr(arg, ty.clone()),
            ),
        );
        let out = locals.alloc(local(&format!("result{n}"), INT));
        let mut call = user_call(callee);
        call.args.push(load(pointer(&ty, 4096), None));
        statements.push(call_value(out, call));
        statements.push(expr_stmt(store(
            pointer(&INT, 4100 + 4 * n as u64),
            None,
            local_expr(out, INT),
        )));
    }
    let run = builder.user_fn_full("run", vec![], INT, locals, statements);
    returns(&mut builder, run, load(pointer(&INT, 4104), None));
    run_engines(
        &compile(builder, run),
        r#"
        const {memory,scoop_main}=new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;
        const m=new DataView(memory.buffer);
        for(const b of [255,128,0,127]){
            m.setUint8(4096,b);
            if(scoop_main()!==b||m.getInt32(4100,true)!==m.getInt8(4096))throw Error("wrong sign extension");
        }
    "#,
    );
}
