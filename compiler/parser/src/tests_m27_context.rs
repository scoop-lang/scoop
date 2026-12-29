use crate::tests::{ok, only_function};
use scoop_ast::{ContextParameterLabel, Expr, FunctionBody, StatementKind};

#[test]
fn ordered_using_parameters_and_scope_keep_source_spans() {
    let source =
        "using(request: Request, _: Logger)\nfun run() = handle(Request(request)) { request }";
    let file = ok(source);
    let function = only_function(&file);
    assert_eq!(function.context_parameters.len(), 2);
    assert!(
        matches!(&function.context_parameters[0].label, ContextParameterLabel::Named(name) if name.text == "request")
    );
    assert!(matches!(
        &function.context_parameters[1].label,
        ContextParameterLabel::Unnamed(_)
    ));
    let FunctionBody::Expr(body) = &function.body else {
        panic!("expression body");
    };
    let Expr::Handle { items, body, span } = body.as_ref() else {
        panic!("handle block");
    };
    assert!(matches!(&items[0].value, Some(Expr::Var(name)) if name.text == "request"));
    assert_eq!(
        &source[span.start as usize..span.end as usize],
        "handle(Request(request)) { request }"
    );
    assert_eq!(body.statements.len(), 1);
    let dump = scoop_ast::dump(&file);
    assert!(dump.contains("request: Request\n"));
    assert!(dump.contains("Handle\n"));
    assert!(!dump.contains("Lambda"));
}

#[test]
fn local_using_function_and_control_flow_are_lexical() {
    let file = ok(
        "fun outer() {\nusing(_: String) fun local() {}\nhandle(Context(\"x\"))\n{ while (true) { break }; return }\n}",
    );
    let FunctionBody::Block(body) = &only_function(&file).body else {
        panic!("block");
    };
    assert!(
        matches!(&body.statements[0].kind, StatementKind::LocalFunction(function) if function.context_parameters.len() == 1)
    );
    assert!(matches!(
        &body.statements[1].kind,
        StatementKind::Expr(Expr::Handle { .. })
    ));
}

#[test]
fn qualified_handle_and_calls_without_blocks_remain_ordinary() {
    let file = ok("fun run() { service.handle(1) { 2 }; handle(3) }");
    let dump = scoop_ast::dump(&file);
    assert!(!dump.contains("Handle"));
    assert!(dump.contains("Lambda"));
}

#[test]
fn enum_using_members_are_distinct_from_a_variant_named_using() {
    let file = ok(
        "enum Choice { using(val value: String), Ready\nusing(value: String) fun read(): String = value\n}",
    );
    let scoop_ast::Decl::Enum(declaration) = &file.declarations[0] else {
        panic!("enum declaration");
    };
    assert_eq!(declaration.variants.len(), 2);
    assert_eq!(declaration.variants[0].name.text, "using");
    assert_eq!(declaration.methods[0].context_parameters.len(), 1);
}

#[test]
fn property_and_member_targets_retain_the_list() {
    let file = ok(
        "interface View {\nusing(_: String) fun read()\nusing(_: String) val value: Long\n}\nusing(_: String) val computed: Long get() = 3",
    );
    let scoop_ast::Decl::Interface(interface) = &file.declarations[0] else {
        panic!("interface");
    };
    assert_eq!(interface.methods[0].context_parameters.len(), 1);
    assert_eq!(interface.properties[0].context_parameters.len(), 1);
    let scoop_ast::Decl::Global(property) = &file.declarations[1] else {
        panic!("property");
    };
    assert_eq!(property.context_parameters.len(), 1);
}

#[test]
fn malformed_prefixes_and_scope_values_are_diagnosed_at_the_boundary() {
    for (source, expected) in [
        ("using() fun bad() {}", "cannot be empty"),
        (
            "using(a: String = \"x\") fun bad() {}",
            "cannot have defaults",
        ),
        (
            "using(a: String) using(b: String) fun bad() {}",
            "one `using` prefix",
        ),
        ("@NoGC using(a: String) fun bad() {}", "before annotations"),
        ("using(a: String); fun bad() {}", "may only prefix"),
        ("using(a: String) class Bad", "may only prefix"),
        (
            "using(vararg a: String) fun bad() {}",
            "using parameter name",
        ),
        ("using(a) fun bad() {}", "after using parameter name"),
        ("fun bad() = handle() {}", "at least one effect"),
        ("fun bad() = handle(Flag()) {}", "one expression"),
    ] {
        let diagnostics = crate::parse(source).expect_err(source);
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains(expected)),
            "{source}: {diagnostics:?}"
        );
    }
}
