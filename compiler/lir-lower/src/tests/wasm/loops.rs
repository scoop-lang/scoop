use super::*;

#[test]
fn only_the_multi_entry_inner_region_needs_a_dispatcher() {
    for multiple in [false, true] {
        let mut builder = Builder::new();
        let mut locals = Arena::new();
        let n = locals.alloc(var("n", INT));
        let mut blocks = Arena::new();
        let [entry, head, choose, left, right, exit] =
            ["entry", "head", "choose", "left", "right", "exit"]
                .map(|name| cfg_block(&mut blocks, name));
        let next = |limit, yes, no| mir::Terminator::Branch {
            profile: None,
            weights: None,
            cond: integer_compare_expr(
                mir::IntegerKind::SIGNED_32,
                mir::IntegerComparisonOperator::LessThan,
                local_expr(n, INT),
                int_expr(limit),
            ),
            then_block: yes,
            else_block: no,
        };
        let advance = |step| {
            assign(
                n,
                integer_binary_expr(
                    mir::IntegerKind::SIGNED_32,
                    mir::IntegerBinaryOperator::Add,
                    local_expr(n, INT),
                    int_expr(step),
                ),
            )
        };
        set_cfg_block(
            &mut blocks,
            entry,
            vec![val_decl(n, load(pointer(&INT, 4096), None))],
            mir::Terminator::Goto(head),
            None,
        );
        set_cfg_block(&mut blocks, head, vec![], next(10, choose, exit), None);
        set_cfg_block(
            &mut blocks,
            choose,
            vec![],
            if multiple {
                next(0, left, right)
            } else {
                mir::Terminator::Goto(left)
            },
            None,
        );
        set_cfg_block(
            &mut blocks,
            left,
            vec![advance(1)],
            next(5, right, head),
            None,
        );
        set_cfg_block(
            &mut blocks,
            right,
            vec![advance(2)],
            next(5, left, head),
            None,
        );
        set_cfg_block(
            &mut blocks,
            exit,
            vec![],
            mir::Terminator::Return {
                value: local_expr(n, INT),
            },
            None,
        );
        let run = builder.user_fn_body(
            "run",
            vec![],
            INT,
            mir::Body {
                profile_entry: None,
                exception_states: Default::default(),
                locals,
                blocks,
                entry,
                loop_headers: vec![mir::LoopHeader::new(head)],
            },
        );
        let bytes = compile(builder, run);
        let mut tables = Vec::new();
        for payload in wasmparser::Parser::new(0).parse_all(&bytes) {
            if let wasmparser::Payload::CodeSectionEntry(body) = payload.unwrap() {
                for op in body.get_operators_reader().unwrap() {
                    if let wasmparser::Operator::BrTable { targets } = op.unwrap() {
                        tables.push(targets.len() + 1);
                    }
                }
            }
        }
        assert_eq!(tables, if multiple { vec![2] } else { vec![] });
        run_engines(
            &bytes,
            &format!(
                r#"
        const {{memory,scoop_main}}=new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;
        for (const [input,expected] of [[-1,{}],[0,{}],[1,10],[25,25]]) {{
            new DataView(memory.buffer).setInt32(4096,input,true);
            const result=scoop_main();
            if (result!==expected) throw new Error(input+" -> "+result+" expected "+expected);
        }}"#,
                if multiple { 11 } else { 10 },
                if multiple { 11 } else { 10 }
            ),
        );
    }
}
