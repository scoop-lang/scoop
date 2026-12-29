use super::*;

#[test]
fn local_functions_bind_contexts_at_their_own_entry() {
    with_source(
        r#"
        fun use(): String {
            using(value: Context<String>)
            fun read(): String = value
            return handle(Context("local")) { read() }
        }
    "#,
        |export| {
            let function = export
                .functions
                .values()
                .find(|f| f.name.ends_with(".read"))
                .unwrap();
            let hir::FunctionKind::User(body) = &function.kind else {
                panic!("source body")
            };
            assert!(matches!(&body.statements[0].kind,
                hir::StatementKind::ValDecl { init, .. } if matches!(&init.kind, hir::ExprKind::FieldAccess { receiver, .. } if matches!(receiver.kind, hir::ExprKind::ContextLookup(_)))));
        },
    );
}

#[test]
fn methods_extensions_and_computed_properties_keep_context_contracts() {
    with_source(
        r#"
        class Request(val id: Int)
        interface Reader {
            using(request: Context<Request>)
            fun read(): Int
            using(request: Context<Request>)
            val current: Int
        }
        class ReaderImpl : Reader {
            using(other: Context<Request>)
            override fun read(): Int = other.id
            using(other: Context<Request>)
            override val current: Int get() = other.id
        }
        using(request: Context<Request>)
        fun Request.plus(offset: Int = 1): Int = this.id + request.id + offset
        fun use(request: Request): Int = handle(Context(request)) {
            val reader: Reader = ReaderImpl()
            reader.read() + reader.current + request.plus()
        }
    "#,
        |_| {},
    );
}

#[test]
fn override_requirements_preserve_count_order_and_exact_types() {
    for contract in [
        "",
        "using(b: Context<String>, a: Context<Request>)",
        "using(a: Context<Request>)",
    ] {
        rejects(
            &format!(
                r#"
            class Request
            interface Reader {{
                using(a: Context<Request>, b: Context<String>)
                fun read(): Int
            }}
            class ReaderImpl : Reader {{
                {contract}
                override fun read(): Int = 1
            }}
        "#
            ),
            "using requirements must have the same count, order and exact types",
        );
    }
}

#[test]
fn inherited_context_conflicts_are_rejected_without_a_body() {
    rejects(
        r#"
        interface First { using(value: Context<String>) fun read(): Int }
        interface Second { fun read(): Int }
        interface Both : First, Second {}
    "#,
        "inherits conflicting using requirements",
    );
}

#[test]
fn a_stored_property_cannot_implement_a_contextual_property() {
    rejects(
        r#"
        interface Reader { using(value: Context<String>) val length: Int }
        class ReaderImpl(override val length: Int) : Reader
    "#,
        "using requirements must have the same count, order and exact types",
    );
}

#[test]
fn inherited_class_implementations_must_match_new_interface_obligations() {
    rejects(
        r#"
        open class Base { open fun read(): Int = 1 }
        interface Reader { using(value: Context<String>) fun read(): Int }
        class Derived : Base(), Reader
    "#,
        "using requirements must have the same count, order and exact types",
    );
}
