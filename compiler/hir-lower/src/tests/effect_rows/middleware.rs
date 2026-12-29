//! Quantification belongs to a method slot, not an interface instance.
use super::{RequestedConeKind, hir, lower, rejects};

const API: &str = r#"
    public effect Trace
    public effect Blocking
    public class IOException : Throwable()
    public interface Middleware {
        public fun <effect E> invoke(next: () -> String !E): String !{Trace, ..E}
    }
    fun trace() !{Trace} {}
    class Reader {
        public fun read(): String !{Blocking, Throw<IOException>} = "read"
    }
    fun expectedRead() !{Trace, Blocking, Throw<IOException>} {}
"#;

const LOGGED: &str = r#"
    class Logged : Middleware {
        public override fun <effect F> invoke(next: () -> String !F): String !{Trace, ..F} {
            trace()
            try { return next() } finally { trace() }
        }
    }
"#;

#[test]
fn interface_calls_instantiate_the_same_slot_independently() {
    let pure = r#"fun pure(m: Middleware): String = m.invoke { "hello" }"#;
    let read = "fun readThrough(m: Middleware, r: Reader): String = m.invoke { r.read() }";
    // Even when the only implementation ignores its callback, a call through
    // Middleware must still use the entire instantiated slot contract.
    let ignore = r#"
        class Ignore : Middleware {
            public override fun <effect F> invoke(next: () -> String !F): String !{} = "ignored"
        }
    "#;
    for implementation in [LOGGED, ignore] {
        for (first, second) in [(pure, read), (read, pure)] {
            let source = format!("{API}{implementation}{first}\n{second}");
            lower(&source, RequestedConeKind::Library, |module| {
                let function = |name: &str| {
                    module
                        .functions
                        .iter()
                        .find(|(_, f)| f.name == name)
                        .unwrap()
                        .0
                };
                let slot = function("Middleware.invoke");
                assert!(matches!(
                    module.functions[slot].method.unwrap().dispatch,
                    hir::MethodDispatch::Interface(_)
                ));
                assert_eq!(
                    module.functions[slot].genericity,
                    hir::FunctionGenericity::Plain
                );
                let contract = &module.effect_contracts[&slot];
                assert_eq!(contract.bounds.len(), 1);
                assert!(matches!(
                    contract.row.pass.as_slice(),
                    [(hir::effect_rows::Parameter(0), _)]
                ));
                for (caller, expected) in [("pure", "trace"), ("readThrough", "expectedRead")] {
                    let id = function(caller);
                    let hir::FunctionKind::User(body) = &module.functions[id].kind else {
                        panic!("expected a source body for {caller}");
                    };
                    let hir::StatementKind::Return { value } =
                        &body.statements.last().unwrap().kind
                    else {
                        panic!("expected a return in {caller}");
                    };
                    let hir::ExprKind::MethodCall {
                        callee:
                            hir::MethodCallee::Callable(hir::CallableTarget::Local(
                                hir::Callable::Method(application),
                            )),
                        ..
                    } = &value.kind
                    else {
                        panic!("expected an ordinary method application in {caller}");
                    };
                    let method = &module.method_applications[*application];
                    assert!(matches!(
                        method.owner,
                        hir::MethodOwnerApplication::Interface(_)
                    ));
                    assert_eq!(method.function, slot);
                    assert_eq!(
                        module.effect_contracts[&id].row,
                        module.effect_contracts[&function(expected)].row,
                        "{caller}"
                    );
                }
            })
            .unwrap();
        }
    }
}

#[test]
fn overrides_must_accept_every_legal_middleware_callback() {
    for signature in [
        "<effect F> invoke(next: () -> String !F): String !{Trace, Blocking, ..F}",
        "<effect F> invoke(next: () -> String !F): String !{Trace, ..F} where Blocking !in F",
        "invoke(next: () -> String !{}): String !{Trace}",
    ] {
        rejects(
            &format!("{API} class Bad : Middleware {{ public override fun {signature} = next() }}"),
            "override of `Bad.invoke` violates its inherited effect contract",
        );
    }
}
