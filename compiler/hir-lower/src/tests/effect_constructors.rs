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

fn rejects(source: &str, expected: &str) {
    let errors = check(source).unwrap_err();
    assert!(
        errors.iter().any(|d| d.message.contains(expected)),
        "{source}\n{errors:#?}"
    );
}

#[test]
fn class_initialization_checks_field_block_base_and_secondary_delegation() {
    for source in [
        "class C() !{} { val x: Int = touch() }",
        "class C() !{} { init { touch() } }",
        "open class Base() !{Audit}\nclass C() !{} : Base()",
        "class C(val n: Int) { constructor() !{} : this(touch()) {} }",
        "class C(val n: Int) !{Audit} { constructor() !{} : this(0) {} }",
        "class C(val n: Int) { constructor() !{} : this(0) { touch() } }",
    ] {
        rejects(source, "constructor effect row does not cover");
    }
}

#[test]
fn inferred_class_and_struct_initializers_propagate_to_their_callers() {
    for source in [
        "class C { val x: Int = touch() }",
        "class C() !{..} { init { touch() } }",
        "struct C(val x: Int) { constructor() : this(touch()) {} }",
        "struct C(val x: Int) !{Audit} { constructor() : this(1) {} }",
    ] {
        rejects(
            &format!("{source}\nfun test(): C !{{}} = C()"),
            "effect row of `test` does not cover",
        );
    }
    rejects(
        "class C() forbids {Audit} { init { touch() } }",
        "constructor may propagate forbidden effects",
    );
    check("class C { val x: Int = touch() }\nfun test(): C !{} = handle(Audit) { C() }").unwrap();
}

#[test]
fn stored_callbacks_use_the_contract_at_both_read_and_write_sites() {
    check("class C(val callback: () -> Int !{})\nfun invoke(c: C): Int !{} = c.callback()")
        .unwrap();
    rejects(
        "class C(val callback: () -> Int !{})\nfun make(): C = C({ touch() })",
        "does not satisfy the required effect contract",
    );
    rejects(
        "class C { val callback: () -> Int !{} = { touch() } }",
        "does not satisfy the required effect contract",
    );
    rejects(
        "struct C(val callback: () -> Int !{Audit})\nfun invoke(c: C): Int !{} = c.callback()",
        "effect row of `invoke` does not cover",
    );
}

#[test]
fn getter_setter_and_bodyless_slots_have_separate_contracts() {
    rejects("val value: Int get() !{} = touch()", "does not cover");
    rejects(
        "var value: Int get() = 1\n    set(v) !{} { touch() }",
        "does not cover",
    );
    check("interface I { val x: Int get() !{} }\nfun test(i: I): Int !{} = i.x").unwrap();
    check(
        "abstract class A { public abstract val x: Int get() !{} }\nfun test(a: A): Int !{} = a.x",
    )
    .unwrap();
    rejects(
        "interface I { val x: Int }\nfun test(i: I): Int !{} = i.x",
        "does not cover Ω",
    );
    rejects(
        "abstract class A { public abstract val x: Int get() !{Audit} }
         fun test(a: A): Int !{} = a.x",
        "does not cover {Audit}",
    );
    rejects(
        "abstract class A { public abstract val x: Int get() !{} }
         class B: A() { public override val x: Int get() = touch() }",
        "violates its inherited effect contract",
    );
    rejects(
        "interface I { val x: Int get() !{} }\nclass C : I { public override val x: Int get() = touch() }",
        "violates its inherited effect contract",
    );
}

#[test]
fn public_rows_only_expose_the_declared_exception_bound() {
    let provider = r#"
        package reading
        private class Hidden: Throwable()
        public fun read(): Int !{Throw<Throwable>} = throw Hidden()
        public val result: Int get() !{Throw<Throwable>} = throw Hidden()
        public abstract class Slot {
            public abstract val value: Int get() !{Throw<Throwable>}
        }
    "#;
    let consume = |row: &str| {
        let source = format!(
            "import reading.*
             fun use(slot: Slot): Int !{{{row}}} = read() + result + slot.value"
        );
        m23_generic_body_consumption::with_provider_consumer(provider, &source, |_, _, _, _, _| ())
    };
    consume("Throw<Throwable>").unwrap();
    let errors = consume("").unwrap_err();
    assert!(
        errors
            .iter()
            .any(|d| d.message.contains("Throw<Throwable>")),
        "{errors:?}"
    );
    for row in ["", " !{Throw<Hidden>}"] {
        for signature in ["public fun read(): Int", "public val result: Int get()"] {
            rejects(
                &format!("private class Hidden: Throwable()\n{signature}{row} = throw Hidden()"),
                "exposes type `Hidden` outside its access domain",
            );
        }
    }
}

#[test]
fn imported_constructor_contracts_retain_marker_effects_and_aliases() {
    const PROVIDER: &str = r#"
        package audited
        public effect Record { public handle }
        public effectalias Audit = {Record}
        public class Token public constructor() !Audit
        public class Wrap<T> public constructor(val item: T) !Audit
    "#;
    for call in ["Token()", "Wrap(1)"] {
        let compile = |body: &str| {
            let user = format!("import audited.*\nfun make() !{{}} {{ val result = {body} }}");
            super::m23_generic_body_consumption::with_provider_consumer(
                PROVIDER,
                &user,
                |_, _, _, _, _| (),
            )
        };
        let errors = compile(call).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|error| error.message.contains("does not cover")
                    && error.message.contains("Record")),
            "{errors:?}"
        );
        compile(&format!("handle(Record) {{ {call} }}")).unwrap();
    }
}

#[test]
fn callbacks_invoked_by_an_initializer_are_inferred_per_construction() {
    let declaration = "class Deferred(f: () -> Int) { val result: Int = f() }";
    check(&format!(
        "{declaration}\nfun pure(): Deferred !{{}} = Deferred({{ 1 }})"
    ))
    .unwrap();
    rejects(
        &format!("{declaration}\nfun bad(): Deferred !{{}} = Deferred({{ touch() }})"),
        "effect row of `bad` does not cover",
    );
}

#[test]
fn imported_fields_preserve_declared_callback_contracts() {
    const PROVIDER: &str = r#"
        package callbacks
        public struct Supplier<T>(val action: () -> T !{})
        public class Owner public constructor(public val action: () -> Int !{})
    "#;
    super::m23_generic_body_consumption::with_provider_consumer(
        PROVIDER,
        "import callbacks.*\nfun first(value: Supplier<Int>): Int !{} = value.action()\nfun second(value: Owner): Int !{} = value.action()",
        |_, _, _, _, _| (),
    )
    .unwrap();
}

#[test]
fn imported_callback_effects_use_the_field_owners_type_arguments() {
    const PROVIDER: &str = r#"
        package callbacks
        public effect Read<T>(T)
        public struct Reader<T>(val action: () -> Int !{Read<T>})
    "#;
    let compile = |argument: &str| {
        let source = format!(
            "import callbacks.*\nfun run(value: Reader<Int>): Int !{{Read<{argument}>}} = value.action()"
        );
        super::m23_generic_body_consumption::with_provider_consumer(
            PROVIDER,
            &source,
            |_, _, _, _, _| (),
        )
    };
    compile("Int").unwrap();
    let errors = compile("String").unwrap_err();
    assert!(
        errors
            .iter()
            .any(|err| err.message.contains("does not cover") && err.message.contains("Read")),
        "{errors:?}"
    );
}

#[test]
fn a_nonreturning_constructor_does_not_widen_an_unreachable_closure() {
    check(
        "fun run(action: () -> Unit !{Throw<Throwable>}) { action() }
         class Failing { init { throw IllegalStateException() }; fun ready() {} }
         fun use() !{Throw<Throwable>} {
             run { val value = Failing(); run { value.ready() } }
         }",
    )
    .unwrap();
}

mod bounds;

#[test]
fn global_callback_storage_checks_initialization_and_reassignment() {
    check("val callback: () -> Int !{} = { 1 }\nfun run(): Int !{} = callback()").unwrap();
    rejects(
        "val callback: () -> Int !{} = { touch() }",
        "does not satisfy the required effect contract",
    );
    rejects(
        "var callback: () -> Int !{} = { 1 }\nfun write() { callback = { touch() } }",
        "does not satisfy the required effect contract",
    );
}

#[test]
fn inferred_callback_storage_keeps_immutable_initializers() {
    check(
        r#"
        val action = { 7 }
        class Holder<T>(val seed: T) {
            val read = { seed }
            val copy = read
        }
        fun use(): Int !{} = action() + Holder(8).copy()
    "#,
    )
    .unwrap();
    for source in [
        "val action = { touch() }\nfun use(): Int !{} = action()",
        "class Holder { val action = { touch() } }\nfun use(): Int !{} = Holder().action()",
        "class Holder(input: () -> Int) { val action = input }\nfun use(h: Holder): Int !{} = h.action()",
        "var action = { 7 }\nfun use(): Int !{} = action()",
    ] {
        rejects(source, "effect row of `use` does not cover");
    }
}

#[test]
fn captured_callback_storage_waits_for_the_constructor_value_before_casting() {
    check(
        r#"
        class Prepared<T>(action: () -> T !{}) {
            val read: () -> Int !{Throw<Throwable>} = when (val value: Any = action) {
                is () -> Int -> ({ (value as () -> Int)() })
                else -> ({ 0 })
            }
        }
    "#,
    )
    .unwrap();
    rejects(
        r#"
        class Prepared(value: Any) {
            val read: () -> Int !{Throw<Throwable>} = { (value as () -> Int)() }
        }
    "#,
        "does not satisfy the required effect contract",
    );
}
