use super::m23_ordinary_core_only::support::{parsed_ordinary_text, trusted_core};
use crate::{CurrentConeSources, lower_current_cone};
use scoop_hir as hir;

mod contracts;
mod generics;

fn with_source(source: &str, verify: impl FnOnce(&hir::ExportHir)) {
    let core = trusted_core();
    let parsed = parsed_ordinary_text(source);
    let world = core.world(parsed.cone());
    let input = CurrentConeSources::try_new(
        &parsed,
        core.foundation.import_core_inputs(&core.interface).unwrap(),
        &world,
    )
    .unwrap();
    let output = lower_current_cone(scoop_identity::RequestedConeKind::Library, &input)
        .unwrap_or_else(|errors| panic!("{errors:#?}\n{source}"));
    verify(output.output().export.module());
}

fn rejects(source: &str, expected: &str) {
    let core = trusted_core();
    let parsed = parsed_ordinary_text(source);
    let world = core.world(parsed.cone());
    let input = CurrentConeSources::try_new(
        &parsed,
        core.foundation.import_core_inputs(&core.interface).unwrap(),
        &world,
    )
    .unwrap();
    let errors = lower_current_cone(scoop_identity::RequestedConeKind::Library, &input)
        .err()
        .expect("invalid context source must be rejected");
    assert!(
        errors.iter().any(|error| error.message.contains(expected)),
        "{errors:#?}\n{source}"
    );
}

#[test]
fn reference_keys_keep_symbolic_types_and_named_contexts_out_of_value_parameters() {
    with_source(
        r#"
        public class Request(val id: Int)
        using(request: Context<Request>, _: Context<String>)
        public fun read(offset: Int = 1): Int = request.id + offset
        using(value: Context<T>)
        fun <T: ref> identity(): T = value
        using(values: Context<Array<T>>)
        fun <T> first(): T = values[0]
    "#,
        |export| {
            let function = export
                .functions
                .values()
                .find(|function| function.name == "read")
                .unwrap();
            assert_eq!(function.params.len(), 1);
            assert_eq!(function.context_parameters.len(), 2);
            let declarations = hir::CanonicalCallableInterfacesV1::from_export_hir(export).unwrap();
            let record = declarations
                .records()
                .iter()
                .find(|record| record.context_parameters().len() == 2)
                .unwrap();
            assert_eq!(record.context_parameters()[0].name().as_str(), "request");
            assert_eq!(record.context_parameters()[1].name().as_str(), "_");
            assert_eq!(record.parameters().parameters().len(), 1);
        },
    );
}

#[test]
fn context_keys_require_non_null_managed_references() {
    for key in [
        "Int",
        "String?",
        "(Int, Int)",
        "Ptr<Int>",
        "FunPtr<() -> Unit>",
    ] {
        rejects(
            &format!("using(value: Context<{key}>) fun read() {{}}"),
            "must satisfy `ref`",
        );
    }
    rejects(
        "using(value: Context<T>) fun <T> read() {}",
        "must satisfy `ref`",
    );
    rejects(
        "interface Service {}\nusing(value: Context<T>) fun <T: Service> read() {}",
        "must satisfy `ref`",
    );
}

#[test]
fn context_names_and_keys_are_distinct_and_entry_locals_are_immutable() {
    rejects(
        "using(value: Context<String>) fun read(value: Int) {}",
        "duplicate using or value parameter",
    );
    rejects(
        "using(a: Context<String>, b: Context<String>) fun read() {}",
        "duplicate effect key",
    );
    rejects(
        "typealias Text = String\nusing(a: Context<String>, b: Context<Text>) fun read() {}",
        "duplicate effect key",
    );
    rejects(
        "using(value: Context<String>) fun read() { value = \"changed\" }",
        "immutable",
    );
    rejects(
        "using(value: Context<String>) fun read(text: String = value) {}",
        "value",
    );
}

#[test]
fn contexts_obey_signature_visibility_and_no_gc_effects() {
    rejects(
        "private class Secret\nusing(secret: Context<Secret>) public fun read() {}",
        "exposes type `Secret`",
    );
    rejects(
        "using(value: Context<String>) @NoGC fun read() {}",
        "using declarations cannot be annotated",
    );
    rejects(
        "@NoGC fun read(value: String) { handle(Context(value)) {} }",
        "NoGC",
    );
}

#[test]
fn distinct_effects_with_the_same_payload_and_marker_bindings() {
    with_source(
        r#"
        effect Left(Int)
        effect Right(Int)
        effect Value<T>(T)
        effect Optional(Int?)
        effect Scoped { internal handle }
        using(a: Left, b: Right, _: Value<Int>)
        fun read(): Int = a + b + ask<Value<Int>>()
        fun test(): Int = handle(Left(1), Right(2), Value(3), Optional(None), Scoped) {
            val saved: Int?? = askOrNone<Optional>()
            read()
        }
        "#,
        |export| {
            let read = export
                .functions
                .values()
                .find(|f| f.name == "read")
                .unwrap();
            let parameters = &read.context_parameters;
            assert_eq!(parameters.len(), 3);
            assert_ne!(parameters[0].ty, parameters[1].ty);
            assert_ne!(parameters[0].ty, parameters[2].ty);
        },
    )
}

#[test]
fn duplicate_type_diagnostics_identify_effect_declarations() {
    rejects(
        "effect Request(Int)\nclass Request",
        "duplicate type `Request` (already declared as an effect)",
    );
    rejects(
        "required effect Transaction\neffect Transaction",
        "duplicate type `Transaction` (already declared as an effect)",
    );
    rejects(
        "effect IO\neffectalias Work = {IO}\nclass Work",
        "duplicate type `Work` (already declared as an effect alias)",
    );
}

#[test]
fn queries_and_handlers_respect_type_parameter_shadowing() {
    with_source(
        r#"
        effect Request(Int)
        fun <T> ask(): String !{} = "ordinary"
        fun <T> askOrNone(): String !{} = "ordinary"
        fun <Request> ordinary(): String !{} {
            val value: String = ask<Request>()
            return askOrNone<Request>()
        }
        fun requiredQuery(): Int !{Request} = ask<Request>()
        fun optionalQuery(): Int? !{} = askOrNone<Request>()
        "#,
        |_| {},
    );
    rejects(
        "effect Request(Int)\nfun <Request> read() { handle(Request(1)) {} }",
        "expected an effect declaration",
    );
}

#[test]
fn handling_obeys_payload_shape_and_visibility() {
    for (source, expected) in [
        (
            "effect IO\nfun test() { handle(IO) {} }",
            "cannot be handled here",
        ),
        (
            "effect IO { internal handle }\nfun test() { handle(IO(1)) {} }",
            "takes no payload",
        ),
        (
            "effect Request(Int)\nfun test() { handle(Request) {} }",
            "requires a payload",
        ),
        (
            "effect IO\nusing(_: IO) fun test() {}",
            "using requires a payload effect",
        ),
        (
            "effect IO\nfun test() { ask<IO>() }",
            "ask requires a payload effect",
        ),
        (
            "effect IO\nfun test() { askOrNone<IO>() }",
            "askOrNone requires a payload effect",
        ),
        (
            "private effect IO { public handle }",
            "handle visibility cannot exceed",
        ),
        (
            "fun test() { handle(Throw<Throwable>) {} }",
            "Throw cannot appear",
        ),
        (
            r#"fun test() { handle(Context("x"), Context("y")) {} }"#,
            "duplicate effect key",
        ),
    ] {
        rejects(source, expected);
    }
}

#[test]
fn duplicate_handler_keys_under_substitution_are_rejected() {
    rejects(
        r#"
        effect Value<T>(T)
        fun <A, B> both(a: A, b: B) { handle(Value(a), Value(b)) {} }
        fun use() { both(1, 2) }
        "#,
        "duplicate effect key after specialization of handle",
    );
}

#[test]
fn query_syntax_leaves_non_effect_type_arguments_to_ordinary_overloads() {
    with_source(
        r#"
        fun <T> ask(): Int = 1
        fun <T> askOrNone(): Int = 2
        fun use(): Int = ask<Int>() + askOrNone<String>()
        "#,
        |_| {},
    );
}

#[test]
fn effect_aliases_are_resolved_in_the_declaration_scope() {
    with_source(
        r#"
        public effect Request(Int)
        public effect Work { public handle }
        public effectalias Both = {..One, Request}
        public effectalias One = {Work}
        fun run() !Both { ask<Request>() }
        fun caller() !{} { handle(Work, Request(3)) { run() } }
        "#,
        |export| {
            let both = export
                .classes
                .values()
                .find(|decl| decl.name == "Both")
                .unwrap();
            assert!(matches!(
                both.effect,
                Some(hir::EffectDeclaration::Alias(_))
            ));
        },
    );
    rejects(
        "private effect Work\npublic effectalias Names = {Work}",
        "exposes type `Work`",
    );
    rejects(
        "effect Work\neffectalias Names = {Work}\nfun test() { handle(Names) {} }",
        "requires a single effect",
    );
}

#[test]
fn requiredness_follows_the_effect_declaration_after_expansion_and_substitution() {
    with_source(
        r#"
        public effect Trace<T>
        public required effect Transaction<T> { internal handle }
        public effect Tenant(Int)
        public required effect Explicit(Int)
        public effectalias Access = {Trace<Int>, Transaction<Int>, Tenant, Explicit}
        fun aliased() !Access {}
        fun <T> generic() !{Trace<T>, Transaction<T>} {}
        fun specialized() { generic<String>() }
        fun handled() !{Trace<Int>} { handle(Transaction<Int>) { generic<Int>() } }
        "#,
        |export| {
            let requirements = |name: &str| {
                let (id, _) = export
                    .functions
                    .iter()
                    .find(|(_, f)| f.name == name)
                    .unwrap();
                let mut keys = Vec::new();
                export.effect_contracts[&id].map(|key| {
                    keys.push((
                        hir::type_name(export, *key),
                        export.is_required_effect(*key),
                    ));
                });
                keys.sort();
                keys
            };
            assert_eq!(
                requirements("aliased"),
                [
                    ("Explicit".to_owned(), true),
                    ("Tenant".to_owned(), true),
                    ("Trace<Int>".to_owned(), false),
                    ("Transaction<Int>".to_owned(), true),
                ]
            );
            assert_eq!(
                requirements("specialized"),
                [
                    ("Trace<String>".to_owned(), false),
                    ("Transaction<String>".to_owned(), true),
                ]
            );
            assert_eq!(requirements("handled"), [("Trace<Int>".to_owned(), false)]);
        },
    );
}

#[test]
fn payload_visibility_diagnostics_describe_the_effect() {
    rejects(
        "private class Token\npublic effect Session(Token)",
        "signature of effect `Session` exposes type `Token`",
    );
}
