use super::*;
use mir::{ExprKind as E, Type as M};

fn text(id: mir::ImmortalConstId) -> mir::Expr {
    expr(M::String, E::StringConst(id))
}

#[test]
fn constants_use_stable_traced_references_and_only_live_bytes_are_linked() {
    let mut b = Builder::new();
    let first = b.string("中\0文");
    let second = b.string("other");
    let _unreachable = b.string("not linked");
    let stores = [first, second]
        .into_iter()
        .enumerate()
        .map(|(i, id)| {
            let identical = expr(
                M::Boolean,
                E::Binary {
                    op: mir::BinOp::RefEq,
                    lhs: Box::new(text(first)),
                    rhs: Box::new(text(id)),
                },
            );
            expr_stmt(store(
                pointer(&M::Boolean, 4096 + i as u64),
                None,
                identical,
            ))
        })
        .collect();
    let run = b.user_fn_full("run", vec![], INT, Arena::new(), stores);
    returns(&mut b, run, load(pointer(&INT, 4096), None));
    let module = compile(b, run);
    let mut segments = vec![];
    for payload in wasmparser::Parser::new(0).parse_all(&module) {
        if let wasmparser::Payload::DataSection(data) = payload.unwrap() {
            for segment in data {
                segments.push(segment.unwrap().data);
            }
        }
    }
    assert_eq!(segments.len(), 2);
    assert!(segments.contains(&"中\0文".as_bytes()));
    run_engines(
        &module,
        r#"
        let {scoop_main}=new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;
        if(scoop_main()!==1||scoop_main()!==1)throw Error("static identity");
    "#,
    );
}

#[test]
fn copies_decode_utf8_and_compare_bytes_after_an_embedded_zero() {
    use mir::{RuntimeFn as R, StringConcatPart as Part, StringCopyOperation as C};
    let mut b = Builder::new();
    let byte = M::Integer(mir::IntegerKind::UNSIGNED_8);
    let scalar = M::Integer(mir::IntegerKind::UNSIGNED_32);
    let buffer = b.mutable_array("Bytes", byte.clone());
    let prefix = b.string("a雪");
    let expected = b.string("a雪\0🙂");
    let later = b.string("a雪\0🙃");
    let mut locals = Arena::new();
    let raw = locals.alloc(local("raw", M::String));
    let combined = locals.alloc(local("combined", M::String));
    let bytes = locals.alloc(local("bytes", buffer.clone()));
    let copy = locals.alloc(local("copy", M::String));
    let number = locals.alloc(local("scalar", scalar.clone()));
    let length = locals.alloc(local("length", LONG));
    let order = locals.alloc(local("order", LONG));
    let same = locals.alloc(local("same", LONG));
    let s = |id| local_expr(id, M::String);
    let bytes_value = || local_expr(bytes, buffer.clone());
    let convert = |ty, op| expr(ty, E::StringCopy(Box::new(op), None));
    let combine = expr(
        M::String,
        E::StringConcat(vec![
            Part::Value(text(prefix)),
            Part::Literal("\0".to_string()),
            Part::Value(s(raw)),
        ]),
    );
    let run = b.user_fn_full(
        "run",
        vec![],
        INT,
        locals,
        vec![
            val_decl(
                raw,
                convert(
                    M::String,
                    C::Utf8 {
                        pointer: pointer(&byte, 4096),
                        length: long_expr(4),
                    },
                ),
            ),
            val_decl(combined, combine),
            call_value(length, runtime_call(R::StringByteLength, vec![s(combined)])),
            call_value(
                number,
                runtime_call(R::StringCharacterAtByte, vec![s(combined), long_expr(5)]),
            ),
            call_value(
                same,
                runtime_call(R::StringCompare, vec![s(combined), text(expected)]),
            ),
            call_value(
                order,
                runtime_call(R::StringCompare, vec![s(combined), text(later)]),
            ),
            val_decl(bytes, convert(buffer.clone(), C::ToBytes(s(combined)))),
            expr_stmt(convert(
                M::Unit,
                C::ByteRangeIntoBytes {
                    source: bytes_value(),
                    source_offset: long_expr(0),
                    target: bytes_value(),
                    target_offset: long_expr(1),
                    length: long_expr(4),
                    overlapping: true,
                },
            )),
            val_decl(
                copy,
                convert(
                    M::String,
                    C::FromBytePrefix {
                        array: bytes_value(),
                        length: long_expr(5),
                    },
                ),
            ),
            expr_stmt(store(pointer(&LONG, 4112), None, local_expr(length, LONG))),
            expr_stmt(store(pointer(&LONG, 4120), None, local_expr(order, LONG))),
            expr_stmt(store(pointer(&LONG, 4128), None, local_expr(same, LONG))),
            expr_stmt(store(
                pointer(&scalar, 4136),
                None,
                local_expr(number, scalar.clone()),
            )),
            call_value(
                number,
                runtime_call(R::StringCharacterAtByte, vec![s(copy), long_expr(2)]),
            ),
        ],
    );
    returns(
        &mut b,
        run,
        mir::Expr::integer_conversion(
            mir::IntegerConversion::new(mir::IntegerKind::UNSIGNED_32, mir::IntegerKind::SIGNED_32),
            local_expr(number, scalar),
        ),
    );
    let input = seal_strong_input(b.finish(run));
    let members = codegen::emit(&lower_wasm(&input)).unwrap();
    let exact = |ty: &M| {
        lir::wasm::TypeRef::from(
            input
                .module()
                .meta
                .source_exact_types
                .get(ty)
                .unwrap()
                .identity_record()
                .id(),
        )
    };
    // String and the destination array can be structurally equivalent to the
    // engine. Check the nominal owner before assembly canonicalizes the types.
    let code = &members.code.functions[&body(&input, run).into()].code;
    let copy = code
        .iter()
        .position(|op| matches!(op, Fragment::ArrayNew(owner, _) if *owner == exact(&buffer)))
        .unwrap();
    let length = code[..copy].iter().rev().find_map(|op| match op {
        Fragment::StructGet(owner, 0) => Some(*owner),
        _ => None,
    });
    assert_eq!(length, Some(exact(&M::String)));
    let module = codegen::assemble(&[members], entry(body(&input, run)))
        .unwrap()
        .module;
    wasmparser::Validator::new().validate_all(&module).unwrap();
    run_engines(
        &module,
        r#"
        let {scoop_main,memory}=new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;
        let m=new DataView(memory.buffer);
        new Uint8Array(memory.buffer,4096,4).set([0xf0,0x9f,0x99,0x82]);
        for(let i=0;i<2;++i){
            if(scoop_main()!==0x96ea||m.getInt32(4136,true)!==0x1f642)throw Error("UTF-8");
            if(m.getBigInt64(4112,true)!==9n||m.getBigInt64(4120,true)!==-1n||m.getBigInt64(4128,true)!==0n)throw Error("length or order");
        }
    "#,
    );
}
