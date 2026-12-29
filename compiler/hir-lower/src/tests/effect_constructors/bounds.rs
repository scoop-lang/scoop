use super::*;

#[test]
fn nominal_bounds_preserve_callback_slots_for_reads_and_writes() {
    let box_type = "open class Box<T>(var value: T)";
    check(&format!(
        "{box_type}
        fun <B : Box<() -> Int !{{}}>> read(box: B): Int !{{}} = box.value()
        fun <B> update(box: B) !{{}} where B : Box<() -> Int !{{}}> {{
            box.value = {{ 2 }}
        }}
        fun run(): Int !{{}} {{
            val box = Box<() -> Int !{{}}> {{ 1 }}
            update(box)
            return read(box)
        }}"
    ))
    .unwrap();
    for code in [
        "fun <B : Box<() -> Int !{}>> update(box: B) { box.value = { touch() } }",
        "fun <B : Box<() -> Int !{}>> read(box: B): Int = box.value()
         fun run(box: Box<() -> Int !{Audit}>): Int = read(box)",
        "fun <B : Box<() -> Int !{Audit}>> update(box: B) { box.value = { touch() } }
         fun run(box: Box<() -> Int !{}>) { update(box) }",
    ] {
        rejects(
            &format!("{box_type}\n{code}"),
            "does not satisfy the required effect contract",
        );
    }
}

#[test]
fn imported_nominal_bounds_preserve_the_invariant_callback_contract() {
    const PROVIDER: &str = r#"
        package callbacks
        public effect Audit { public handle }
        public open class Box<T> public constructor(public var value: T)
        public fun <B : Box<() -> Int !{}>> read(box: B): Int !{} = box.value()
    "#;
    let compile = |row: &str| {
        let source = format!(
            "import callbacks.*\nfun run(box: Box<() -> Int !{{{row}}}>): Int !{{}} = read(box)"
        );
        m23_generic_body_consumption::with_provider_consumer(PROVIDER, &source, |_, _, _, _, _| ())
    };
    compile("").unwrap();
    let errors = compile("Audit").unwrap_err();
    assert!(
        errors.iter().any(|e| e
            .message
            .contains("does not satisfy the required effect contract")),
        "{errors:?}"
    );
}

#[test]
fn inherited_bounds_follow_the_declaration_slots_across_multiple_parents() {
    let header = "
        open class Box<T>(var value: T) { fun get(): T = value }
        open class Parent<T>(item: T): Box<T>(item)
        class Child<A, B>(val other: A, item: B): Parent<B>(item)
        class Pure: Parent<() -> Int !{}>({ 1 })
        class Audited: Parent<() -> Int !{Audit}>({ touch() })
        fun <B: Box<() -> Int !{}>> read(box: B): Int !{} = box.value()
    ";
    check(&format!(
        "{header}
        fun use(child: Child<() -> Int !{{Audit}}, () -> Int !{{}}>): Int !{{}} {{
            val parent: Box<() -> Int !{{}}> = child
            child.value = {{ 3 }}
            val readBound = child::get
            return read(child) + read(Pure()) + parent.value() + child.get()() + readBound()()
        }}"
    ))
    .unwrap();
    for source in [
        "fun run(): Int = read(Audited())",
        "fun run(x: Child<() -> Int !{}, () -> Int !{Audit}>): Int = read(x)",
        "fun run(x: Pure) { x.value = { touch() } }",
        "class Incorrect: Box<() -> Int !{}>({ touch() })",
        "fun run(x: Box<() -> Int !{}>): Int = read<Box<() -> Int !{Audit}>>(x)",
    ] {
        rejects(
            &format!("{header}\n{source}"),
            "does not satisfy the required effect contract",
        );
    }
}

#[test]
fn a_consumer_projects_the_imported_parent_before_checking_the_bound() {
    const PROVIDER: &str = r#"
        package callbacks
        public effect Audit { public handle }
        public fun touch(): Int !{Audit} = 42
        public open class Box<T> public constructor(public var value: T)
        public class Pure public constructor(): Box<() -> Int !{}>({ 1 })
        public class Audited public constructor(): Box<() -> Int !{Audit}>({ touch() })
        public fun <B: Box<() -> Int !{}>> read(box: B): Int !{} = box.value()
    "#;
    let compile = |actual: &str| {
        let source = format!("import callbacks.*\nfun run(box: {actual}): Int !{{}} = read(box)");
        m23_generic_body_consumption::with_provider_consumer(PROVIDER, &source, |_, _, _, _, _| ())
    };
    compile("Pure").unwrap();
    let errors = compile("Audited").unwrap_err();
    assert!(
        errors.iter().any(|e| e
            .message
            .contains("does not satisfy the required effect contract")),
        "{errors:?}"
    );
}

#[test]
fn inherited_interface_contracts_survive_a_concrete_receiver() {
    let source = "
        interface Reader<T> { fun read(): T !{} }
        class Pure: Reader<() -> Int !{}> {
            override fun read(): () -> Int !{} = { 1 }
        }
        class Traced: Reader<() -> Int !{Audit}> {
            override fun read(): () -> Int !{Audit} = { touch() }
        }
        fun <R: Reader<() -> Int !{}>> run(reader: R): Int !{} = reader.read()()
    ";
    check(&format!("{source}\nfun use(): Int !{{}} = run(Pure())")).unwrap();
    rejects(
        &format!("{source}\nfun use(): Int = run(Traced())"),
        "does not satisfy the required effect contract",
    );
}

#[test]
fn generic_override_slots_follow_result_and_parameter_variance() {
    let header = "
        interface Reader<T> { fun read(): T !{} }
        interface Writer<T> { fun write(value: T) !{} }
    ";
    check(&format!(
        "{header}
        class Pure: Reader<() -> Int !{{Audit}}> {{
            override fun read(): () -> Int !{{}} = {{ 1 }}
        }}
        class Permissive: Writer<() -> Int !{{}}> {{
            override fun write(value: () -> Int !{{Audit}}) {{}}
        }}"
    ))
    .unwrap();
    for source in [
        "class Bad: Reader<() -> Int !{}> {
            override fun read(): () -> Int !{Audit} = { touch() }
        }",
        "class Bad: Writer<() -> Int !{Audit}> {
            override fun write(value: () -> Int !{}) {}
        }",
        "interface Access<T> { val item: T get() !{} }
         class Bad: Access<() -> Int !{}> {
             public override val item: () -> Int !{Audit} get() = { touch() }
         }",
    ] {
        rejects(
            &format!("{header}\n{source}"),
            "violates its inherited effect contract",
        );
    }
}

#[test]
fn an_imported_override_checks_the_applied_parent_callback() {
    const PROVIDER: &str = r#"
        package callbacks
        public interface Reader<T> { public fun read(): T !{} }
    "#;
    let compile = |row: &str| {
        let source = format!(
            "import callbacks.*
            public effect Audit {{ public handle }}
            fun touch(): Int !{{Audit}} = 1
            class Impl: Reader<() -> Int !{{{row}}}> {{
                public override fun read(): () -> Int !{{Audit}} = {{ touch() }}
            }}"
        );
        m23_generic_body_consumption::with_provider_consumer(PROVIDER, &source, |_, _, _, _, _| ())
    };
    compile("Audit").unwrap();
    let errors = compile("").unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| e.message.contains("violates its inherited effect contract")),
        "{errors:?}"
    );
}

#[test]
fn erased_instance_checks_only_recover_a_contract_when_the_view_is_used() {
    check(
        "fun erase(value: Any): Any = value
         fun checkOnly(value: Any): Boolean !{} = value is MutableArray<() -> Unit>
         fun checkExpression(value: Any): Boolean !{} = erase(value) !is MutableArray<() -> Unit>
         fun checkFlow(value: Any): Int !{} {
             if (value is MutableArray<() -> Unit>) { return 1 }
             return 0
         }",
    )
    .unwrap();
    for body in [
        "if (value is MutableArray<() -> Unit>) { value[0L] = { Unit } }",
        "val known = value is MutableArray<() -> Unit>
         if (known) { val items: MutableArray<() -> Unit> = value }",
        "if (value !is MutableArray<() -> Unit>) { return }
         val items = value
         items[0L] = { Unit }",
        "if (value is MutableArray<() -> Unit>) {
             val change = { value[0L] = { Unit } }
             change()
         }",
    ] {
        rejects(
            &format!("fun unsafeRead(value: Any) {{ {body} }}"),
            "cannot recover an invariant",
        );
    }
    rejects(
        "fun call(value: Any) {
        if (value is (() -> Unit) -> Unit) { value { touch() } }
    }",
        "does not satisfy",
    );
}

#[test]
fn companion_methods_retain_host_arguments_but_share_stored_callbacks() {
    let source = "
        class Store<T> {
            companion object {
                private var slot: T? = None
                fun identity(value: T): T = value
                fun remember(value: T) { slot = Some(value) }
                fun recall(): T = slot!!
            }
        }
    ";
    check(&format!(
        "{source}
        fun use(): Int !{{}} {{
            val next = Store<() -> Int !{{}}>.identity {{ 3 }}
            Store<() -> Int !{{Audit}}>.remember {{ touch() }}
            val other = Store<() -> Int !{{}}>.Companion.identity {{ 4 }}
            return next() + other()
        }}"
    ))
    .unwrap();
    for body in [
        "Store<() -> Int !{}>.identity { touch() }",
        "Store<() -> Int !{}>.recall()()",
    ] {
        rejects(
            &format!("{source}\nfun bad() {{ {body} }}"),
            "does not satisfy the required effect contract",
        );
    }
}

#[test]
fn imported_companion_methods_take_the_callers_host_contract() {
    const PROVIDER: &str = r#"
        package callbacks
        public class Box<T> public constructor(public val value: T) {
            public companion object {
                public fun forward(box: Box<T>): Box<T> = box
            }
        }
    "#;
    let compile = |row: &str| {
        let source = format!(
            "import callbacks.*
            public effect Audit {{ public handle }}
            fun run(box: Box<() -> Int !{{{row}}}>): Int !{{}} =
                Box<() -> Int !{{}}>.forward(box).value()"
        );
        m23_generic_body_consumption::with_provider_consumer(PROVIDER, &source, |_, _, _, _, _| ())
    };
    compile("").unwrap();
    let errors = compile("Audit").unwrap_err();
    assert!(
        errors.iter().any(|e| e
            .message
            .contains("does not satisfy the required effect contract")),
        "{errors:?}"
    );
}

#[test]
fn literal_contracts_may_reference_their_enclosing_row_binder() {
    check(
        "fun capture(read: () -> Int): (() -> Unit) -> (() -> Int) {
         val f: (() -> Unit) -> (() -> Int) = { _: () -> Unit -> ({ read() }) }
         return f
     }",
    )
    .unwrap();
}

#[test]
fn reference_identity_does_not_propagate_a_callback_as_the_boolean_result() {
    check(
        "fun equal(a: () -> Int !{Audit}, b: (() -> Int !{Audit})?): Boolean !{} =
        when (b) {
            case Some(val nested) -> a === nested
            case None -> false
        }",
    )
    .unwrap();
}

#[test]
fn all_paths_to_an_invariant_parent_must_agree_before_any_member_is_used() {
    let source = "
        interface Base<T> {}
        interface Left: Base<() -> Int !{}> {}
        interface Right: Base<() -> Int !{Audit}> {}
        interface AlsoPure: Base<() -> Int !{}> {}
    ";
    check(&format!("{source}\nclass Good: Left, AlsoPure")).unwrap();
    rejects(
        &format!("{source}\nclass Bad: Left, Right"),
        "incompatible callback contracts on inherited application",
    );
}
