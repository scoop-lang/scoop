use scoop_ast::{
    Decl, DeclarationFragment, DeclaredVisibility, EffectItem, EffectRow, Expr, FunctionBody,
    PropertyBodySyntax, Span, StatementKind, TypeRefKind, VisibilitySyntax,
};
use scoop_parser::{parse, parse_function_body, parse_recovering, parse_type};
use scoop_syntax::SyntaxKind;

fn text(source: &str, span: Span) -> &str {
    &source[span.start as usize..span.end as usize]
}

#[test]
fn required_only_modifies_package_effects_and_preserves_explicit_payload_syntax() {
    let source = "public required effect Transaction { internal handle }\nrequired effect Read<T>(T)\neffect required\nfun required(required: Int): Int = required";
    let file = parse(source).unwrap();
    let [
        Decl::Effect(marker),
        Decl::Effect(payload),
        Decl::Effect(ordinary),
        Decl::Function(function),
    ] = file.declarations.as_slice()
    else {
        panic!("three effects and a function")
    };
    assert!(marker.is_required);
    assert!(marker.payload.is_none());
    assert_eq!(text(source, marker.span), source.lines().next().unwrap());
    assert!(payload.is_required);
    assert!(payload.payload.is_some());
    assert!(!ordinary.is_required);
    assert_eq!(ordinary.name.text, "required");
    assert_eq!(function.name.text, "required");
    assert!(scoop_ast::dump(&file).contains("required effect Transaction { internal handle }"));

    let broken = "import =\nrequired effect Next\nfun keep() {}";
    let parsed = parse_recovering(broken).unwrap();
    assert!(parsed.syntax().descendants().any(|node| {
        node.kind() == SyntaxKind::EffectDecl && node.text() == "required effect Next"
    }));
}

#[test]
fn effects_and_aliases_preserve_qualified_atoms_and_handler_visibility() {
    let source = r#"public effect 读<T: ref>(T) { internal handle }
effect Clock
effectalias Stable = {a.读<() -> Unit !{}>, Clock, ..b.Flags,}
"#;
    let parsed = parse_recovering(source).unwrap();
    let [
        Decl::Effect(read),
        Decl::Effect(clock),
        Decl::EffectAlias(alias),
    ] = parsed.ast().unwrap().declarations.as_slice()
    else {
        panic!("two effects and an alias")
    };
    assert_eq!(text(source, read.name.span), "读");
    assert_eq!(text(source, read.payload.as_ref().unwrap().span), "T");
    assert_eq!(read.type_params.len(), 1);
    assert!(matches!(
        read.handle_visibility,
        VisibilitySyntax::Explicit {
            visibility: DeclaredVisibility::Internal,
            ..
        }
    ));
    assert!(clock.payload.is_none());
    assert_eq!(clock.handle_visibility, VisibilitySyntax::Omitted);
    let [
        EffectItem::Atom(read),
        EffectItem::Atom(_),
        EffectItem::Spread(flags),
    ] = alias.target.items.as_slice()
    else {
        panic!("ordered set items")
    };
    assert!(matches!(read.kind, TypeRefKind::Qualified { .. }));
    assert_eq!(text(source, read.span), "a.读<() -> Unit !{}>");
    assert_eq!(flags.to_string(), "b.Flags");
    assert_eq!(parsed.syntax().text().to_string(), source);
    assert!(parsed.declarations().iter().any(
        |decl| decl.kind == SyntaxKind::EffectAliasDecl && decl.source_span == Some(alias.span)
    ));
}

#[test]
fn mixed_parameters_constraints_and_left_associative_rows() {
    let source = "fun <T, effect E, U, effect F> run(f: () -> T !E): U !(E + F - {a.Read<T>, ..IO} + {Audit}) forbids {Blocking} where T: Bound, a.Read<U> !in F, U: ref = f()";
    let file = parse(source).unwrap();
    let Decl::Function(function) = &file.declarations[0] else {
        panic!()
    };
    assert_eq!(function.type_params.len(), 2);
    assert_eq!(
        function
            .effect_params
            .iter()
            .map(|id| id.text.as_str())
            .collect::<Vec<_>>(),
        ["E", "F"]
    );
    assert_eq!(function.where_clause.as_ref().unwrap().constraints.len(), 2);
    assert_eq!(
        text(source, function.effect_constraints[0].span),
        "a.Read<U> !in F"
    );
    assert_eq!(
        text(source, function.effects.span.unwrap()),
        "!(E + F - {a.Read<T>, ..IO} + {Audit}) forbids {Blocking}"
    );
    let Some(EffectRow::Union { left, .. }) = function.effects.row.as_deref() else {
        panic!()
    };
    let EffectRow::Difference { left, right, .. } = left.as_ref() else {
        panic!()
    };
    assert!(matches!(left.as_ref(), EffectRow::Union { .. }));
    assert_eq!(text(source, right.span), "{a.Read<T>, ..IO}");
    assert!(scoop_ast::dump(&file).contains("<T, effect E, U, effect F>"));
    let file = parse("fun <effect E> run(f: () -> Unit !E) where Blocking !in E = f()").unwrap();
    let Decl::Function(function) = &file.declarations[0] else {
        panic!()
    };
    assert!(function.where_clause.is_none());
    assert_eq!(function.effect_constraints.len(), 1);
}

#[test]
fn nearest_arrow_and_all_body_suffix_forms_remain_distinct() {
    let file = parse("fun make(): (() -> Int !{Random}) !{} = { 1 }\nfun open() !{Audit, ..E, ..,} = 1\nfun inferred() = 2\nfun checked() forbids {IO} = 3").unwrap();
    let [
        Decl::Function(make),
        Decl::Function(open),
        Decl::Function(inferred),
        Decl::Function(checked),
    ] = file.declarations.as_slice()
    else {
        panic!()
    };
    let TypeRefKind::Function(callback) = &make.return_ty.as_ref().unwrap().kind else {
        panic!()
    };
    assert!(
        matches!(callback.effects.row.as_deref(),Some(EffectRow::Set(set)) if set.items.len()==1)
    );
    assert!(
        matches!(make.effects.row.as_deref(),Some(EffectRow::Set(set)) if set.items.is_empty() && set.open.is_none())
    );
    assert!(
        matches!(open.effects.row.as_deref(),Some(EffectRow::Set(set)) if set.items.len()==2 && set.open.is_some())
    );
    assert!(inferred.effects.row.is_none() && inferred.effects.forbids.is_none());
    assert!(checked.effects.row.is_none() && checked.effects.forbids.is_some());
    let ty = parse_type("suspend A.() -> () -> Int !E forbids {IO}").unwrap();
    let TypeRefKind::Function(outer) = ty.kind else {
        panic!()
    };
    assert!(outer.effects.span.is_none());
    let TypeRefKind::Function(inner) = outer.return_type.kind else {
        panic!()
    };
    assert!(inner.effects.row.is_some() && inner.effects.forbids.is_some());
}

#[test]
fn constructor_property_requirement_and_literal_suffixes_belong_to_their_owners() {
    let file = parse(
        r#"class C(val x: Int) !{IO} {
    constructor() !{} : this(0) {}
}
struct Box(val x: Int) forbids {IO}
var p: Int
    get() !{Read} = 1
    set(x) forbids {Write} {}
fun <T> run(x: T) where requires(v: T) { v.run(): Unit !{IO} } = fun(): Int !{IO} { return 1 }
"#,
    )
    .unwrap();
    let [
        Decl::Class(c),
        Decl::Struct(b),
        Decl::Global(p),
        Decl::Function(f),
    ] = file.declarations.as_slice()
    else {
        panic!()
    };
    let scoop_ast::ClassConstructorDecl::Declared(primary) = &c.constructor else {
        panic!()
    };
    assert!(primary.effects.row.is_some());
    assert!(
        c.secondary_constructors()
            .next()
            .unwrap()
            .effects
            .row
            .is_some()
    );
    assert!(b.constructor_effects.forbids.is_some());
    let PropertyBodySyntax::Computed(accessors) = &p.body else {
        panic!()
    };
    assert!(accessors.getter.as_ref().unwrap().effects.row.is_some());
    assert!(accessors.setter.as_ref().unwrap().effects.forbids.is_some());
    assert!(
        f.where_clause.as_ref().unwrap().requirements[0].calls[0]
            .effects
            .row
            .is_some()
    );
    assert!(
        matches!(&f.body,FunctionBody::Expr(expr) if matches!(expr.as_ref(),Expr::AnonymousFunction {effects,..} if effects.row.is_some()))
    );
}

#[test]
fn queries_and_lexical_handlers_do_not_reserve_ordinary_names() {
    let source = r#"{ handle(a.Read<String>(ask<Request>()), Blocking, Id(askOrNone<b.Id>()),) { return 1 }
`handle`(1) { 2 }
obj.handle(2) { 3 }
handle(4)
`ask`<Int>()
ask<Int>(1)
obj.ask<T>()
using(5)
context(1) { 6 }
}"#;
    let block = parse_function_body(source).unwrap();
    let StatementKind::Expr(Expr::Handle { items, body, .. }) = &block.statements[0].kind else {
        panic!()
    };
    assert_eq!(items.len(), 3);
    assert_eq!(
        text(source, items[0].span),
        "a.Read<String>(ask<Request>())"
    );
    assert!(items[1].value.is_none());
    assert!(matches!(&items[0].value, Some(Expr::EffectQuery(call)) if call.callee.text == "ask"));
    assert!(
        matches!(&items[2].value, Some(Expr::EffectQuery(call)) if call.callee.text == "askOrNone")
    );
    assert!(matches!(
        &body.statements[0].kind,
        StatementKind::Return { .. }
    ));
    for statement in &block.statements[1..] {
        assert!(matches!(
            statement.kind,
            StatementKind::Expr(Expr::Call(_) | Expr::MethodCall { .. })
        ));
    }
}

#[test]
fn malformed_effect_syntax_is_rejected_without_dropping_later_items() {
    for source in [
        "effect E()",
        "effect E { handle }",
        "required effectalias Bad = {Clock}",
        "required required effect Bad",
        "required fun run() {}",
        "class C { required effect Bad }",
        "effectalias Bad = {..}",
        "class C<effect E>",
        "class C { effect E }",
        "fun f() !{.., IO} {}",
        "fun f() !(E - R) {}",
        "fun f() !(E + {..}) {}",
        "fun f() !{..}",
        "fun f() forbids {..} {}",
        "fun f() forbids {IO} !{} {}",
        "fun f() = handle(Request = x) {}",
        "fun f() = handle(Request(x, y)) {}",
        "fun f() = handle(Request(value = x)) {}",
        "using(x: () -> Unit) fun f() {}",
        "context(x: Request) fun f() {}",
    ] {
        assert!(parse(source).is_err(), "{source}");
    }
    for ty in ["Int !{}", "() -> Int !{..}", "() -> Int forbids {..}"] {
        assert!(parse_type(ty).is_err(), "{ty}");
    }
    let source = "effectalias X = {IO,, a.Clock}\nfun <effect E> f() !{IO, ..E} where A !in E { handle(B(), Good) { value. } }\nfun next() {}";
    let parsed = parse_recovering(source).unwrap();
    assert!(parsed.ast().is_none());
    assert_eq!(parsed.syntax().text().to_string(), source);
    for (kind, spelling) in [
        (SyntaxKind::EffectAtom, "a.Clock"),
        (SyntaxKind::HandlerItem, "Good"),
    ] {
        assert!(
            parsed
                .syntax()
                .descendants()
                .any(|node| node.kind() == kind && node.text() == spelling),
            "{spelling}"
        );
    }
    assert!(parsed.declaration_data().declarations.iter().any(|fragment| matches!(&fragment.value, DeclarationFragment::FunctionHeader(header) if header.signature.name.text=="f" && header.signature.effect_constraints.len()==1 && header.signature.effects.row.is_some())));
    assert!(
        parsed
            .declarations()
            .iter()
            .any(|decl| decl.name.as_ref().is_some_and(|name| name.text == "next"))
    );
}

#[test]
fn bodyless_accessors_accept_closed_contracts_and_handler_results_can_be_lambdas() {
    parse("abstract class C { public abstract var count: Int get() !{} set(v) !{Write} }").unwrap();
    parse("interface C { val count: Int get() forbids {Write} }").unwrap();
    assert!(parse("abstract class C { public abstract val count: Int get() !{} = 1 }").is_err());
    assert!(parse("interface C { val count: Int get() !{..} }").is_err());
    let file = parse(
        "fun late(id: String): () -> String = handle(RequestId(id)) { ({ ask<RequestId>() }) }",
    )
    .unwrap();
    let Decl::Function(f) = &file.declarations[0] else {
        panic!()
    };
    let FunctionBody::Expr(expr) = &f.body else {
        panic!()
    };
    let Expr::Handle { body, .. } = expr.as_ref() else {
        panic!()
    };
    assert!(matches!(&body.statements[0].kind, StatementKind::Expr(_)));
}
