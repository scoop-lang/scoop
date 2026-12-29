use super::*;

fn check(source: &str) -> Result<hir::Output, Vec<ast::Diagnostic>> {
    let source = format!(
        "public effect Trace {{ public handle }}\nfun traced(): Int !{{Trace}} = 1\n{source}\nfun main() {{}}"
    );
    lower_with_source(
        &[complete_core_file(), scoop_parser::parse(&source).unwrap()],
        &source,
    )
}

#[test]
fn literal_parameters_keep_deep_contracts_with_and_without_annotations() {
    check(
        r#"
        enum Tasks<T> { Ready(T) }
        typealias Task = () -> Int !{Trace}
        fun useTask(tasks: Tasks<Task>): Int !{Trace} = when (tasks) { case Ready(val run) -> run() }
        fun <T> withTasks(input: T, f: (T, Tasks<Task>) -> Int !{Trace}): Int !{Trace} =
            f(input, Tasks.Ready(::traced))
        fun first(): Int !{Trace} = withTasks(1) { x, tasks -> useTask(tasks) }
        fun second(): Int !{Trace} = withTasks(1) { x: Int, tasks: Tasks<Task> -> useTask(tasks) }
        fun third(): Int !{Trace} {
            val caller: (Task) -> Int !{Trace} = { f -> f() }
            return caller(::traced)
        }
    "#,
    )
    .unwrap();
}

#[test]
fn contextual_callback_must_still_fit_the_literal_input_and_output() {
    for body in [
        "withTask { f: () -> Int !{} -> f() }",
        "withTask { f -> f() }",
    ] {
        let errors = check(&format!(
            r#"
            fun withTask(block: (() -> Int !{{Trace}}) -> Int !{{}}): Int !{{}} = block(::traced)
            fun bad(): Int !{{}} = {body}
        "#
        ))
        .unwrap_err();
        assert!(
            errors
                .iter()
                .any(|e| e.message.contains("required effect contract")),
            "{body}: {errors:#?}"
        );
    }
}

#[test]
fn anonymous_function_checks_its_declared_row() {
    let errors =
        check("fun bad() { val f = fun (): Int !{} { return traced() }; f() }").unwrap_err();
    assert!(
        errors.iter().any(|e| e.message.contains("does not cover")),
        "{errors:#?}"
    );
}

#[test]
fn lexical_functions_read_captured_locals_from_the_default_template() {
    check(
        r#"
        fun host(seed: Int, result: Int = if (true) {
            val thunk = { seed }
            fun <T> keep(value: T): Int !{} { return thunk() }
            keep(2)
        } else { 0 }): Int = result
        fun probe(): Int !{} = host(1)
    "#,
    )
    .unwrap();
    let errors = check(
        r#"
        fun host(result: Int = if (true) {
            val thunk = { traced() }
            fun keep(): Int !{} = thunk()
            keep()
        } else { 0 }): Int = result
    "#,
    )
    .unwrap_err();
    assert!(
        errors
            .iter()
            .any(|d| d.message.contains("does not cover {Trace}")),
        "{errors:#?}"
    );
}

#[test]
fn returned_literals_take_nested_inputs_from_the_declared_result() {
    check(
        r#"
        typealias Step = () -> Int !{Trace}
        typealias Handler = (Step) -> Int !{Trace}
        fun expression(): Handler = { step -> step() }
        fun body(): Handler { return { step -> step() } }
        typealias AsyncStep = suspend () -> Int !{Trace}
        typealias AsyncHandler = suspend (Int, AsyncStep) -> Int !{Trace}
        fun middleware(): AsyncHandler = suspend { arg, next -> next() }
    "#,
    )
    .unwrap();
    let errors = check(
        r#"
        typealias Step = () -> Int !{Trace}
        typealias Handler = (Step) -> Int !{}
        fun bad(): Handler = { step -> step() }
    "#,
    )
    .unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("required effect contract")),
        "{errors:#?}"
    );
}

#[test]
fn constructor_callback_parameters_are_visible_in_nested_literals() {
    check(
        r#"
        typealias Step = () -> Int !{Trace}
        typealias Defer = (Step) -> Int !{Trace}
        class Schedule(val defer: Defer)
        struct Task(val defer: Defer)
        enum Choice { Later(Defer) }
        fun invoke(block: Step): Int !{Trace} = block()
        fun schedule(): Schedule = Schedule { action -> invoke { action() } }
        fun task(): Task = Task { action -> invoke { action() } }
        fun choice(): Choice = Choice.Later { action -> invoke { action() } }
    "#,
    )
    .unwrap();
    let errors = check(
        r#"
        class Schedule(val defer: (() -> Int !{Trace}) -> Int !{})
        fun schedule(): Schedule = Schedule { action -> action() }
    "#,
    )
    .unwrap_err();
    assert!(
        errors
            .iter()
            .any(|error| error.message.contains("required effect contract")),
        "{errors:#?}"
    );
}
