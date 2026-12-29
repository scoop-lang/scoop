use super::super::*;

pub(super) fn coroutine_core_declarations() -> Vec<Decl> {
    let continuation = generic_interface_decl(
        "Continuation",
        vec!["T"],
        vec![
            bodyless_method(false, "resume", vec![("value", ty_named("T"))], None),
            bodyless_method(
                false,
                "resumeWithException",
                vec![("exception", ty_named("Throwable"))],
                None,
            ),
        ],
    );
    let task = generic_interface_decl(
        "CoroutineBody",
        vec!["T"],
        vec![with_suspend(bodyless_method(
            false,
            "run",
            vec![],
            Some(ty_named("T")),
        ))],
    );
    let registration = generic_interface_decl(
        "CoroutineSuspension",
        vec!["T"],
        vec![bodyless_method(
            false,
            "register",
            vec![(
                "continuation",
                ty_generic("Continuation", vec![ty_named("T")]),
            )],
            None,
        )],
    );
    let start = intrinsic_generic_fun(
        "startCoroutineExecution",
        "coroutine_start",
        vec!["T"],
        vec![
            ("execution", ty_named("CoroutineExecutionDriver")),
            ("dispatched", ty_named("Boolean")),
            ("task", ty_generic("CoroutineBody", vec![ty_named("T")])),
            (
                "completion",
                ty_generic("Continuation", vec![ty_named("T")]),
            ),
        ],
        None,
    );
    let Decl::Function(mut suspend) = intrinsic_generic_fun(
        "suspendCoroutine",
        "coroutine_suspend",
        vec!["T"],
        vec![(
            "registration",
            ty_generic("CoroutineSuspension", vec![ty_named("T")]),
        )],
        Some(ty_named("T")),
    ) else {
        unreachable!("intrinsic_generic_fun always builds a function declaration")
    };
    suspend.is_suspend = true;

    let work = interface_decl(
        "CoroutineWork",
        vec![bodyless_method(false, "run", vec![], None)],
    );
    let execution = interface_decl(
        "CoroutineExecutionDriver",
        ["start", "resume"]
            .into_iter()
            .map(|name| {
                bodyless_method(
                    false,
                    name,
                    vec![
                        ("work", ty_named("CoroutineWork")),
                        ("queued", ty_named("Boolean")),
                    ],
                    None,
                )
            })
            .collect(),
    );
    vec![
        work,
        execution,
        continuation,
        task,
        registration,
        start,
        Decl::Function(suspend),
    ]
}
