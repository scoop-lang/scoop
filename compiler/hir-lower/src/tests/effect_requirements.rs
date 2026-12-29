use super::*;

fn check(source: &str) -> Result<hir::Output, Vec<ast::Diagnostic>> {
    let source = format!("public effect Audit\npublic fun touch(): Int !{{Audit}} = 1\n{source}");
    lower_library(
        &[complete_core_file(), scoop_parser::parse(&source).unwrap()],
        &source,
    )
}

fn rejects(source: &str, expected: &str) {
    let errors = check(source).unwrap_err();
    assert!(
        errors.iter().any(|d| d.message.contains(expected)),
        "{source}\n{errors:#?}"
    );
}

#[test]
fn structural_calls_propagate_the_declared_bound_in_generic_bodies() {
    check("fun <T> required(value: T): Long !{Throw<Throwable>} where requires(x: T) { x.hash(): Long !{Throw<Throwable>} } = value.hash()").unwrap();
    check("fun <T> read(value: T): Int forbids {Audit} where requires(x: T) { x.read(): Int forbids {Audit} } = value.read()").unwrap();
    for suffix in ["", " !{Audit}"] {
        rejects(
            &format!(
                "fun <T> read(value: T): Int !{{}} where requires(x: T) {{ x.read(): Int{suffix} }} = value.read()"
            ),
            "effect row of `read` does not cover",
        );
    }
    rejects(
        "fun <T> read(value: T): Int where requires(x: T) { x.read(): Int !{Audit} forbids {Audit} } = 1",
        "member requirement permits a forbidden effect",
    );
}

#[test]
fn selected_methods_are_checked_after_selection_including_omitted_defaults() {
    let call = "fun <T> use(value: T): Int where requires(x: T) { x.read(): Int !{} } = 1\nfun test(): Int = use(Box())";
    check(&format!(
        "public class Box public constructor() {{ public fun read(): Int = 1 }}\n{call}"
    ))
    .unwrap();
    for method in [
        "public fun read(): Int = touch()",
        "public fun read(i: Int = touch()): Int = i",
    ] {
        rejects(
            &format!("public class Box public constructor() {{ {method} }}\n{call}"),
            "selected member `read` exceeds",
        );
    }
}

#[test]
fn selected_constructors_and_forwarded_requirements_obey_their_bounds() {
    rejects(
        "public class Box public constructor() !{Audit}\nfun <T> make(): T !{} where requires { T() !{} } = T()\nfun test(): Box = make<Box>()",
        "selected member `constructor` exceeds",
    );
    let forward = "fun <T> read(value: T): Int !{} where requires(x: T) { x.read(): Int !{} } = value.read()\nfun <U> relay(value: U): Int !{} where requires(y: U) { y.read(): Int !{Audit} } = read(value)";
    rejects(forward, "selected member `read` exceeds");
    check(&forward.replace("!{Audit}", "!{}")).unwrap();
}

#[test]
fn requirements_use_the_rows_inferred_from_direct_callback_inputs() {
    let source = "public class Box public constructor() { public fun read(): Int !{Audit} = 1 }\nfun <T, effect E> read(value: T, block: () -> Int !E): Int !E where requires(x: T) { x.read(): Int !E } = value.read()\nfun test(): Int = read(Box()) { touch() }";
    check(source).unwrap();
    rejects(
        &source.replace("{ touch() }", "{ 1 }"),
        "selected member `read` exceeds",
    );
}

#[test]
fn structural_requirements_are_instantiated_across_cones() {
    const PROVIDER: &str = r#"
        package structural
        public effect Inspect<T>
        public fun <T> read(value: T): Int !{Inspect<T>} where requires(x: T) {
            x.read(): Int !{Inspect<T>}
            x.audit(): Int !{}
        } = value.read()
    "#;
    let compile = |arg: &str| {
        let consumer = format!(
            "import structural.*\npublic class Box public constructor() {{ public fun read(): Int !{{Inspect<{arg}>}} = 1\npublic fun audit(): Int = 0 }}\nfun test(): Int !{{Inspect<Box>}} = read(Box())"
        );
        super::m23_generic_body_consumption::with_provider_consumer(
            PROVIDER,
            &consumer,
            |_, _, _, _, _| (),
        )
    };
    compile("Box").unwrap();
    let errors = compile("String").unwrap_err();
    assert!(
        errors
            .iter()
            .any(|d| d.message.contains("selected member `read` exceeds")
                && d.message.contains("Inspect")),
        "{errors:?}"
    );
}

#[test]
fn member_only_row_is_supplied_by_the_selected_implementation() {
    let source = r#"
        public class Box public constructor() { public fun read(): Int !{Audit} = 1 }
        public class Pure public constructor() { public fun read(): Int !{} = 1 }
        fun <T, effect E> read(value: T): Int !E where requires(x: T) {
            x.read(): Int !E
        } = value.read()
        fun pure(): Int !{} = read(Pure())
        fun tracked(): Int !{Audit} = read(Box())
    "#;
    check(source).unwrap();
    rejects(
        &source.replace("tracked(): Int !{Audit}", "tracked(): Int !{}"),
        "does not cover",
    );
}
