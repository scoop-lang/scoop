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
