use super::*;

fn check(source: &str) -> Result<hir::Output, Vec<ast::Diagnostic>> {
    let source = format!(
        "public effect Audit {{ public handle }}\nfun touch(): Int !{{Audit}} = 1\n{source}\nfun main() {{}}"
    );
    lower_with_source(
        &[complete_core_file(), scoop_parser::parse(&source).unwrap()],
        &source,
    )
}

fn rejects(source: &str, message: &str) {
    let errors = check(source).unwrap_err();
    assert!(
        errors.iter().any(|e| e.message.contains(message)),
        "{source}\n{errors:#?}"
    );
}

#[test]
fn variant_construction_checks_each_slot_without_running_the_callback() {
    check(
        r#"
        enum Work { Run(Int, () -> Int !{Audit}) }
        fun make(): Work !{} = Work.Run(4, { touch() })
        fun run(work: Work): Int !{Audit} = when (work) {
            case Run(_, val task) -> task()
        }
    "#,
    )
    .unwrap();
    rejects(
        "enum Work { Run(Int, () -> Int !{}) }\nfun make(): Work = Work.Run(1, { touch() })",
        "does not satisfy the required effect contract",
    );
    rejects(
        "enum Work { Run(() -> Int !{Audit}) }\nfun run(w: Work): Int !{} = when (w) { case Run(val task) -> task() }",
        "effect row of `run` does not cover",
    );
}

#[test]
fn variant_arguments_are_indexed_by_type_parameter_not_payload_position() {
    check(
        r#"
        enum Carrier<T> { Both(Int, T), Empty }
        fun run(c: Carrier<() -> Int !{}>): Int !{} = when (c) {
            case Both(_, val task) -> task()
            case Empty -> 0
        }
        fun make(): Carrier<() -> Int !{}> !{} = Carrier.Both(0, { 1 })
    "#,
    )
    .unwrap();
    rejects(
        "enum Carrier<T> { Both(Int, T) }\nfun make(): Carrier<() -> Int !{}> = Carrier.Both(0, { touch() })",
        "does not satisfy the required effect contract",
    );
}

#[test]
fn imported_payloads_retain_marker_types_and_callback_permissions() {
    const PROVIDER: &str = r#"
        package audited
        public effect Audit { public handle }
        public fun touch(): Int !{Audit} = 1
        public enum Work { Pure(() -> Int !{}), Marked(() -> Int !{Audit}) }
    "#;
    let compile = |source: &str| {
        let user = format!("import audited.*\n{source}");
        super::m23_generic_body_consumption::with_provider_consumer(
            PROVIDER,
            &user,
            |_, _, _, _, _| (),
        )
    };
    let run = "when (w) { case Pure(val p) -> p(); case Marked(val q) -> q() }";
    compile(&format!("fun run(w: Work): Int !{{Audit}} = {run}")).unwrap();
    let errors = compile(&format!("fun run(w: Work): Int !{{}} = {run}")).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| e.message.contains("Audit") && e.message.contains("does not cover")),
        "{errors:#?}"
    );
    let errors = compile("fun make(): Work = Work.Pure({ touch() })").unwrap_err();
    assert!(
        errors.iter().any(|e| e
            .message
            .contains("does not satisfy the required effect contract")),
        "{errors:#?}"
    );
}

#[test]
fn projected_callbacks_keep_both_fixed_and_generic_parts_of_the_contract() {
    check(
        r#"
        enum Carrier<T> { Factory(() -> T !{Audit}) }
        fun run(c: Carrier<() -> Int !{}>): Int !{Audit} = when (c) {
            case Factory(val factory) -> factory()()
        }
        fun pure(): Int !{} = 1
        fun make(): Carrier<() -> Int !{}> !{} = Carrier.Factory({ ::pure })
    "#,
    )
    .unwrap();
    rejects(
        r#"
        enum Carrier<T> { Factory(() -> T !{Audit}) }
        fun run(c: Carrier<() -> Int !{}>): Int !{} = when (c) {
            case Factory(val factory) -> factory()()
        }
    "#,
        "effect row of `run` does not cover",
    );
    rejects(
        r#"
        enum Carrier<T> { Both(T, (T) -> Int !{}) }
        fun pureOnly(f: () -> Int !{}): Int !{} = f()
        fun make(): Carrier<() -> Int !{Audit}> = Carrier.Both({ touch() }, ::pureOnly)
    "#,
        "does not satisfy the required effect contract",
    );
}

#[test]
fn imported_named_payloads_instantiate_marker_arguments() {
    const PROVIDER: &str = r#"
        package reviewed
        public effect Inspect<T>
        public enum Ticket<T> { Run(val seed: T, val action: () -> Int !{Inspect<T>}) }
    "#;
    let compile = |label: &str| {
        let user = format!(
            r#"
            import reviewed.*
            fun run(w: Ticket<String>): Int !{{Inspect<{label}>}} = when (w) {{
                case Run(_, val execute) -> execute()
            }}
        "#
        );
        super::m23_generic_body_consumption::with_provider_consumer(
            PROVIDER,
            &user,
            |_, _, _, _, _| (),
        )
    };
    compile("String").unwrap();
    let errors = compile("Int").unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| e.message.contains("Inspect<String>") && e.message.contains("does not cover")),
        "{errors:#?}"
    );
}
