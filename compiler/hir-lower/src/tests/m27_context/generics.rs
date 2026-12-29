use super::*;

#[test]
fn specialization_rejects_newly_equal_reference_and_array_keys() {
    rejects(
        r#"
        using(a: Context<A>, b: Context<B>)
        fun <A: ref, B: ref> read() {}
        fun use() { read<String, String>() }
        "#,
        "duplicate effect key after specialization",
    );
    rejects(
        r#"
        using(a: Context<Array<A>>, b: Context<Array<B>>)
        fun <A, B> read() {}
        fun use() { read<Int, Int>() }
        "#,
        "duplicate effect key after specialization",
    );
}

#[test]
fn an_owner_type_alone_checks_abstract_and_unused_context_contracts() {
    for declaration in [
        "interface Reader<A: ref, B: ref> { using(a: Context<A>, b: Context<B>) fun read(): Int }",
        "abstract class Reader<A: ref, B: ref> { using(a: Context<A>, b: Context<B>) abstract fun read(): Int }",
        "class Reader<A: ref, B: ref> { using(a: Context<A>, b: Context<B>) fun read(): Int = 1 }",
        "struct Reader<A: ref, B: ref>(val id: Int) { using(a: Context<A>, b: Context<B>) fun read(): Int = id }",
        "enum Reader<A: ref, B: ref> { Ready\n using(a: Context<A>, b: Context<B>) fun read(): Int = 1 }",
    ] {
        rejects(
            &format!("{declaration}\nfun use(reader: Reader<String, String>) {{}}"),
            "duplicate effect key after specialization",
        );
    }
}

#[test]
fn independent_specialization_errors_are_collected_across_callable_bodies() {
    let core = trusted_core();
    let parsed = parsed_ordinary_text(
        r#"
        interface Pair<A: ref, B: ref> { using(a: Context<A>, b: Context<B>) fun read(): Int }
        abstract class AbstractPair<A: ref, B: ref> {
            using(a: Context<A>, b: Context<B>) abstract fun read(): Int
        }
        class UnusedPair<A: ref, B: ref> { using(a: Context<A>, b: Context<B>) fun read(): Int = 1 }
        fun interfaceOnly(value: Pair<String, String>) {}
        fun abstractOnly(value: AbstractPair<String, String>) {}
        fun unusedMethod(value: UnusedPair<String, String>) {}
        "#,
    );
    let world = core.world(parsed.cone());
    let input = CurrentConeSources::try_new(
        &parsed,
        core.foundation.import_core_inputs(&core.interface).unwrap(),
        &world,
    )
    .unwrap();
    let errors = lower_current_cone(scoop_identity::RequestedConeKind::Library, &input)
        .err()
        .expect("each callable exposes an invalid context specialization");
    assert_eq!(errors.len(), 3, "{errors:#?}");
    assert!(errors.iter().all(|error| {
        error
            .message
            .contains("duplicate effect key after specialization")
    }));
}

#[test]
fn distinct_concrete_keys_remain_valid_after_owner_substitution() {
    with_source(
        r#"
        interface Reader<A: ref, B: ref> { using(a: Context<A>, b: Context<B>) fun read(): Int }
        class Implementation<A: ref, B: ref> : Reader<A, B> {
            using(a: Context<A>, b: Context<B>)
            override fun read(): Int = 1
        }
        fun use(reader: Reader<String, Any>) {}
        fun create(): Implementation<String, Any> = Implementation<String, Any>()
        "#,
        |_| {},
    );
}
