//! End-to-end checks on source HIR, before concretization and row erasure.
mod facts;
mod instances;
mod middleware;
use super::m23_ordinary_core_only::support::{parsed_ordinary_text, trusted_core};
use crate::{CurrentConeSources, lower_current_cone};
use scoop_hir as hir;
use scoop_identity::RequestedConeKind;

fn lower(
    source: &str,
    kind: RequestedConeKind,
    check: impl FnOnce(&hir::Module),
) -> Result<(), Vec<scoop_ast::SourceDiagnostic>> {
    let core = trusted_core();
    let parsed = parsed_ordinary_text(source);
    let world = core.world(parsed.cone());
    let input = CurrentConeSources::try_new(
        &parsed,
        core.foundation.import_core_inputs(&core.interface).unwrap(),
        &world,
    )
    .unwrap();
    let result = lower_current_cone(kind, &input)?;
    check(result.output().export.module());
    Ok(())
}

fn accepts(source: &str) {
    lower(source, RequestedConeKind::Library, |_| {})
        .unwrap_or_else(|e| panic!("{e:#?}\n{source}"));
}

fn rejects(source: &str, reason: &str) {
    let errors = lower(source, RequestedConeKind::Library, |_| {}).unwrap_err();
    assert!(
        errors.iter().any(|e| e.message.contains(reason)),
        "{errors:#?}\n{source}"
    );
}

const ERRORS: &str = r#"
    class A : Throwable()
    class B : Throwable()
    class C : Throwable()
    fun translate(block: () -> Unit) {
        try { block() } catch (_: A) { throw B() }
    }
    fun wrapper(block: () -> Unit) { translate(block) }
"#;

#[test]
fn effect_paths_use_instantiated_hits_and_the_scope_at_the_failed_operation() {
    for (source, reason) in [
        (
            "fun bad() !{} { translate { throw A() } }",
            "input {Throw<A>} may emit {Throw<B>}",
        ),
        (
            "fun bad() !{} { translate { throw C() } }",
            "generic input permits {Throw<C>}",
        ),
        (
            "fun bad() !{} { try { throw A() } finally { throw B() } }",
            "finally may replace a pending exception",
        ),
        (
            "effect First(Int)\neffect Second(Int)\nfun bad() !{} { handle(First(1)) { ask<Second>() } }",
            "provided First does not satisfy {Second}",
        ),
    ] {
        let errors = lower(
            &format!("{ERRORS}{source}"),
            RequestedConeKind::Library,
            |_| {},
        )
        .unwrap_err();
        assert!(
            errors
                .iter()
                .flat_map(|e| &e.notes)
                .any(|n| n.message.contains(reason)),
            "{errors:#?}"
        );
    }
}

#[test]
fn catch_effect_is_triggered_only_by_its_remaining_family() {
    let source = format!(
        "{ERRORS}{}",
        r#"
        fun pure() !{} { wrapper { Unit } }
        fun unrelated() !{Throw<C>} { translate { throw C() } }
        fun translated() !{Throw<B>} { wrapper { throw A() } }
        fun caught() !{} {
            try { translate { throw A() } } catch (_: B) { Unit }
        }
    "#
    );
    lower(&source, RequestedConeKind::Library, |module| {
        let contract = |name: &str| {
            &module.effect_contracts[&module
                .functions
                .iter()
                .find(|(_, f)| f.name == name)
                .unwrap()
                .0]
        };
        assert_eq!(contract("translate").row.emit.len(), 1);
        assert_eq!(contract("translate").row, contract("wrapper").row);
    })
    .unwrap();
    rejects(
        &format!("{ERRORS} fun bad() !{{}} {{ wrapper {{ throw A() }} }}"),
        "does not cover",
    );
}

#[test]
fn sibling_catch_does_not_handle_an_exception_from_the_handler() {
    rejects(
        &format!(
            "{ERRORS}{}",
            r#"
        fun bad() !{} {
            try { throw A() } catch (_: A) { throw B() } catch (_: B) { Unit }
        }
    "#
        ),
        "does not cover",
    );
}

#[test]
fn return_break_rethrow_and_finally_preserve_the_right_guard() {
    accepts(&format!(
        "{ERRORS}{}",
        r#"
        fun returnOnA(block: () -> Nothing) {
            try { block() } catch (_: A) { return }
        }
        fun after(block: () -> Nothing) { returnOnA(block); throw B() }
        fun loop(block: () -> Nothing) {
            while (true) {
                try { block() } catch (_: A) { break }
            }
            throw B()
        }
        fun noB() forbids {Throw<B>} { after { throw C() } }
        fun loopNoB() forbids {Throw<B>} { loop { throw C() } }
        fun resume() !{Throw<B>} { try { throw A() } finally { throw B() } }
        fun caught(block: () -> Unit) {
            try { block() } catch (_: A) { Unit } catch (e: Throwable) { throw e }
        }
        fun onlyC() !{Throw<C>} { caught { throw C() } }
        fun onlyA() !{} { caught { throw A() } }
    "#
    ));
}

#[test]
fn masking_and_callback_invocation_are_distinct_from_creation() {
    accepts(
        r#"
        effect Disk { internal handle }
        effect Clock
        effectalias External = {Disk, Clock}
        fun read() !{Disk} { Unit }
        fun <effect E> onWorker(block: () -> Unit !E) !(E - {Disk}) {
            handle(Disk) { block() }
        }
        fun ignore(block: () -> Unit) !{} { Unit }
        fun defer(block: () -> Unit): () -> Unit = { block() }
        fun doWork() !{} forbids {..External} {
            ignore { read() }
            val later = defer { read() }
            onWorker(later)
        }
    "#,
    );
    rejects(
        r#"
        effect Disk
        fun read() !{Disk} { Unit }
        fun defer(block: () -> Unit): () -> Unit = { block() }
        fun bad() !{} { defer { read() }() }
    "#,
        "does not cover",
    );
}

#[test]
fn fixed_upper_bounds_and_inferred_arguments_are_checked_after_solving() {
    rejects(
        r#"
        effect Disk
        fun read() !{Disk} { Unit }
        fun <effect E> safe(block: () -> Unit !E) !E where Disk !in E = block()
        fun bad() { safe { read() } }
    "#,
        "permitted row",
    );
    rejects(
        r#"
        effect Disk
        fun read() !{Disk} { Unit }
        fun bad() { val callback: () -> Unit !{} = { read() }; callback() }
    "#,
        "function value",
    );
    rejects(
        r#"
        effectalias First = {..Second}
        effectalias Second = {..First}
        fun bad() {}
    "#,
        "cyclic effect alias",
    );
}

#[test]
fn recursive_functions_do_not_depend_on_declaration_order() {
    let a = "fun first(flag: Boolean, block: () -> Unit) { if (flag) { second(false, block) } else { block() } }";
    let b = "fun second(flag: Boolean, block: () -> Unit) { first(flag, block) }";
    for (f, g) in [(a, b), (b, a)] {
        let program = format!("{ERRORS}\n{f}\n{g}\nfun clean() !{{}} {{ first(true) {{ Unit }} }}");
        accepts(&program);
        rejects(
            &format!("{program} fun bad() !{{}} {{ second(true) {{ throw C() }} }}"),
            "does not cover",
        );
    }
}

#[test]
fn virtual_dispatch_uses_the_slots_result_type_for_normal_return() {
    rejects(
        &format!(
            "{ERRORS}{}",
            r#"
        open class Base {
            public open fun step(block: () -> Nothing) {
                try { block() } catch (_: A) { return }
            }
        }
        class Child : Base() {
            public override fun step(block: () -> Nothing) { Unit }
        }
        fun through(receiver: Base) forbids {Throw<C>} {
            receiver.step { throw B() }
            throw C()
        }
    "#
        ),
        "forbidden effects",
    );
}

#[test]
fn implicit_exceptions_are_real_catchable_exits() {
    accepts(
        r#"
        fun div(x: Int): Int !{} {
            try { return 4 / x } catch (_: ArithmeticException) { return 0 }
        }
    "#,
    );
    rejects("fun div(x: Int): Int !{} = 4 / x", "does not cover");
}

#[test]
fn only_selected_entries_reject_unmet_requirements_and_only_native_is_implicitly_empty() {
    for (kind, signature) in [
        (RequestedConeKind::Executable, "fun main()"),
        (
            RequestedConeKind::NativeApp,
            "fun appInit(hostApi: Ptr<Unit>, outAppApi: Ptr<Unit>)",
        ),
    ] {
        for code in [
            "required effect Disk\nfun read() !{Disk} {}\nENTRY { read() }",
            "required effect Disk\nENTRY !{Disk} {}",
            "effect Account(Int)\nENTRY { ask<Account>() }",
        ] {
            let source = code.replace("ENTRY", signature);
            let errors = lower(&source, kind, |_| {}).unwrap_err();
            assert!(
                errors
                    .iter()
                    .any(|d| d.message.contains("leaves unhandled effects")),
                "{errors:?}\n{source}"
            );
            accepts(&source);
        }
        for code in [
            "effect IO\nfun read() !{IO} {}\nENTRY { read() }",
            "effect IO\nENTRY !{IO} {}",
            "class Failure : Throwable()\nENTRY { throw Failure() }",
        ] {
            let source = code.replace("ENTRY", signature);
            let result = lower(&source, kind, |module| {
                let (id, _) = module
                    .functions
                    .iter()
                    .find(|(_, f)| f.name == "main")
                    .unwrap();
                let mut labels = module.effect_contracts[&id]
                    .row
                    .constant
                    .cases
                    .iter()
                    .flat_map(|case| &case.boundaries);
                use hir::effect_rows::Region;
                if code.contains("IO") {
                    assert!(labels.any(|label| matches!(label, Region::Marker(_))));
                } else {
                    assert!(
                        labels.any(|label| matches!(label, Region::Exact(_) | Region::Family(_)))
                    );
                }
            });
            if kind == RequestedConeKind::NativeApp {
                assert!(result.is_err(), "{source}");
            } else {
                result.unwrap();
            }
        }
        let explicit =
            format!("effect IO\nfun read() !{{IO}} {{}}\n{signature} !{{}} {{ read() }}");
        assert!(lower(&explicit, kind, |_| {}).is_err());
        let forbidden =
            format!("effect IO\nfun read() !{{IO}} {{}}\n{signature} forbids {{IO}} {{ read() }}");
        assert!(lower(&forbidden, kind, |_| {}).is_err());
        let handled = format!(
            "effect Account(Int)\n{signature} {{ handle(Account(1)) {{ ask<Account>() }} }}"
        );
        lower(&handled, kind, |_| {}).unwrap();
    }
}

#[test]
fn optional_callback_preserves_its_contract_through_a_generic_result() {
    accepts(
        r#"
        class Token(fn: () -> Unit !{}) {
            private var action: (() -> Unit !{})? = Some(fn)
            fun clear() { action = None }
        }
        fun <T> run(block: () -> T): T = block()
        fun keep(value: (() -> Unit !{})?): (() -> Unit !{})? = run { value }
    "#,
    );
    rejects(
        r#"
        effect Disk
        fun read() !{Disk} {}
        fun <T> run(block: () -> T): T = block()
        fun bad(): (() -> Unit !{})? = run { Some(::read) }
    "#,
        "does not satisfy",
    );
}

#[test]
fn generic_projection_accounts_for_every_source_and_checks_consumers() {
    let common = r#"
        effect Disk
        fun read() !{Disk} {}
        fun noop() !{} {}
        fun <T> pick(fallback: T, other: T?): T = other ?: fallback
        fun <T> deliver(value: T, consume: (T) -> Unit) { consume(value) }
        fun pure(block: () -> Unit !{}) !{} { block() }
    "#;
    accepts(&format!(
        "{common} fun ok() !{{}} {{ deliver(::noop, ::pure); pick(::noop, Some(::noop))() }}"
    ));
    rejects(
        &format!("{common} fun cannotNarrow(): () -> Unit !{{}} = pick(::noop, Some(::read))"),
        "does not satisfy",
    );
    rejects(
        &format!("{common} fun cannotSend() {{ deliver(::read, ::pure) }}"),
        "does not satisfy",
    );
}

#[test]
fn a_polymorphic_reference_is_instantiated_once_at_a_storage_boundary() {
    let declarations = r#"
        effect Disk
        fun read() !{Disk} {}
        fun run(block: () -> Unit) { block() }
    "#;
    accepts(&format!(
        "{declarations}{}",
        r#"
        fun call() !{Disk} {
            val selected: (() -> Unit !{Disk}) -> Unit !{Disk} = ::run
            selected { read() }
        }
    "#
    ));
    rejects(
        &format!(
            "{declarations}{}",
            r#"
        fun call() !{} {
            val selected: (() -> Unit !{Disk}) -> Unit !{} = ::run
            selected { read() }
        }
    "#
        ),
        "does not satisfy",
    );
}

#[test]
fn recursive_deliveries_intersect_callback_permissions_after_discovery() {
    let src = r#"
        effect Disk
        fun read() !{Disk} {}
        fun skip(block: () -> Unit !{Disk}) !{} {}
        fun invoke(block: () -> Unit !{}) !{} { block() }
        fun choose(flag: Boolean): (() -> Unit) -> Unit {
            if (flag) return ::skip
            return delayed(flag)
        }
        fun delayed(flag: Boolean): (() -> Unit) -> Unit {
            if (flag) return choose(false)
            return ::invoke
        }
    "#;
    accepts(&format!(
        "{src} fun ok() !{{}} {{ val action = choose(false); action {{ Unit }} }}"
    ));
    rejects(
        &format!("{src} fun bad() !{{}} {{ val action = choose(false); action {{ read() }} }}"),
        "does not satisfy",
    );
}

#[test]
fn a_cast_cannot_assert_a_stronger_erased_function_contract() {
    accepts(
        r#"
        fun identity(value: Int): Int = value
        fun invoke(): Int {
            val erased: Any = ::identity
            val cast = erased as (Int) -> Int !{}
            return cast(5)
        }
    "#,
    );
    rejects(
        r#"
        fun invoke(erased: Any) {
            val invalid = erased as () -> Unit !{}
        }
    "#,
        "does not satisfy",
    );
}

#[test]
fn erased_higher_order_values_do_not_grant_callback_permissions() {
    accepts(
        r#"
        fun erased(x: Any) {
            val f = x as (() -> Unit !{}) -> Unit
            f { Unit }
        }
    "#,
    );
    rejects(
        r#"
        effect Disk
        fun read() !{Disk} {}
        fun erased(x: Any) {
            val f = x as (() -> Unit) -> Unit
            f { read() }
        }
    "#,
        "does not satisfy",
    );
    rejects(
        r#"
        fun erased(x: Any) {
            val invalid = x as MutableArray<() -> Unit>
        }
    "#,
        "cannot recover an invariant",
    );
}

#[test]
fn empty_array_branches_adopt_the_live_callback_contract_in_both_orders() {
    accepts(
        r#"
        fun choose(flag: Boolean, callbacks: Array<() -> Unit !{}>) {
            val left: Array<() -> Unit !{}> = if (flag) callbacks else []
            val right: Array<() -> Unit !{}> = if (flag) [] else callbacks
        }
    "#,
    );
    rejects(
        r#"
        effect Disk
        fun choose(flag: Boolean, callbacks: Array<() -> Unit !{Disk}>) {
            val items: Array<() -> Unit !{}> = if (flag) callbacks else []
        }
    "#,
        "does not satisfy",
    );
}

#[test]
fn optional_callback_array_uses_its_declared_writable_element_after_none() {
    let source = r#"
        typealias Callback = () -> Int
        class Store {
            private val slots: MutableArray<Callback?> = MutableArray<Callback?>(1L) { _ -> None }
            public fun set(cb: Callback) { slots[0L] = Some(cb) }
            public fun get(): Callback? = slots[0L]
        }
    "#;
    accepts(source);
    rejects(
        &format!(
            r#"{source}
            effect Audit
            fun invoke(store: Store): Int forbids {{Audit}} {{
                val cb = store.get()!!
                return cb()
            }}
        "#
        ),
        "forbidden effects",
    );
    rejects(
        r#"
            typealias Pure = () -> Int !{}
            effect Audit
            fun record(): Int !{Audit} = 1
            fun bad() {
                val slots = MutableArray<Pure?>(1L) { _ -> None }
                slots[0L] = Some(::record)
            }
        "#,
        "does not satisfy",
    );
}

#[test]
fn mutable_callback_storage_checks_aliases_and_element_writes() {
    let src = r#"
        effect Disk
        fun read() !{Disk} {}
        fun fill(items: MutableArray<() -> Unit !{Disk}>) {
            items[0L] = ::read
        }
    "#;
    accepts(src);
    rejects(
        &format!(
            "{src}{}",
            r#"
        fun alias(items: MutableArray<() -> Unit !{}>) {
            fill(items)
        }
    "#
        ),
        "does not satisfy",
    );
    rejects(
        &format!(
            "{src}{}",
            r#"
        fun write(items: MutableArray<() -> Unit !{}>) {
            items[0L] = ::read
        }
    "#
        ),
        "does not satisfy",
    );
}

#[test]
fn a_non_returning_argument_supplies_an_empty_positive_input() {
    accepts(
        r#"
        fun stop(): Nothing { while (true) {} }
        fun invoke(action: () -> Unit) { action() }
        fun ok() !{} { invoke(stop()) }
    "#,
    );
}

#[test]
fn generic_construction_keeps_inferred_callback_storage() {
    let src = r#"
        effect Disk
        fun read() !{Disk} {}
        fun pure() !{} {}
        struct Pair<T>(val value: T)
    "#;
    accepts(&format!("{src} fun ok() !{{}} {{ Pair(::pure).value() }}"));
    rejects(
        &format!("{src} fun bad() !{{}} {{ Pair(::read).value() }}"),
        "does not cover",
    );
    rejects(
        &format!("{src} fun bad() {{ val cell = Pair<() -> Unit !{{}}>(::read) }}"),
        "does not satisfy",
    );
}

#[test]
fn derived_tuple_inspection_does_not_merge_uncaptured_temporaries_across_rounds() {
    super::lower_with_sysroot(
        "object TupleInspector : ValueInspector<(Int, String)>\nfun main() {}",
    )
    .unwrap();
}

#[test]
fn constructor_reference_keeps_nested_callback_slots_in_a_generic_call() {
    let source = r#"
        effect IO
        class Props<T>(val value: T)
        fun <T, C> make(input: T, create: (Props<T>) -> C !{}): C = create(Props(input))
        class Reader(val args: Props<() -> Int !{IO}>)
        fun build(action: () -> Int !{IO}): Reader !{} = make(action, ::Reader)
    "#;
    accepts(source);
    accepts(&source.replace("::Reader", "{ props -> Reader(props) }"));
    accepts(&source.replace(
        "make(action, ::Reader)",
        "make<() -> Int !{IO}, Reader>(action, { props -> Reader(props) })",
    ));
    rejects(
        &source.replace(
            "build(action: () -> Int !{IO}",
            "build(action: () -> Int !{}",
        ),
        "does not satisfy",
    );
}

#[test]
fn instantiated_default_effects_point_at_the_evaluation_site() {
    let source = r#"
        effect Disk
        fun read(): Int !{Disk} = 1
        fun load(value: Int = read()) {}
        fun bad() !{} { load() }
    "#;
    let errors = lower(source, RequestedConeKind::Library, |_| {}).unwrap_err();
    let site = errors
        .iter()
        .flat_map(|e| &e.notes)
        .find_map(|n| n.span())
        .unwrap();
    assert_eq!(&source[site.start as usize..site.end as usize], "load()");
}

#[test]
fn default_closure_captures_the_preceding_callbacks_declared_contract() {
    accepts(
        "fun <T> run(value: T, read: (T) -> Int !{}, compute: () -> Int !{} = { read(value) }): Int = compute()
         fun <T> forward(value: T, read: (T) -> Int !{}): Int !{} = run<T>(value, read)",
    );
}

#[test]
fn copying_a_native_address_keeps_its_call_effects_covariant() {
    accepts(
        "@Unsafe fun take(ptr: FunPtr<(Int) -> Int>) {}
         @Unsafe fun deliver(ptr: FunPtr<(Int) -> Int !{}>) { take(ptr) }",
    );
}

#[test]
fn native_callback_storage_preserves_its_declared_contract() {
    let declarations = r#"
        @Extern(name = "callback") @Global var callback: FunPtr<(Int) -> Int !{}>
        @Extern(name = "tls") @ThreadLocal var tls: FunPtr<(Int) -> Int !{}>?
    "#;
    accepts(&format!(
        "{declarations}
        @Unsafe fun read(): FunPtr<(Int) -> Int !{{}}> = callback
        @Unsafe fun indirect(): FunPtr<(Int) -> Int !{{}}>? = addressOf(tls).load()
        @Unsafe fun invoke(): Int !{{}} = callback(5)
    "
    ));
    for assignment in [
        "callback = f",
        "tls = Some(f)",
        "addressOf(callback).store(f)",
    ] {
        rejects(
            &format!(
                "{declarations}
                @Unsafe fun write(f: FunPtr<(Int) -> Int>) {{ {assignment} }}"
            ),
            "does not satisfy the required effect contract",
        );
    }
}

#[test]
fn generic_class_callback_storage_projects_aliases_at_reads_and_writes() {
    let declarations = r#"
        effect Trace
        effect Other
        typealias Task = () -> Int !{Trace}
        class Tasks<T>(var run: T)
        fun trace(): Int !{Trace} = 1
        fun other(): Int !{Other} = 2
    "#;
    accepts(&format!(
        "{declarations}{}",
        r#"
        fun run(tasks: Tasks<Task>): Int !{Trace} = tasks.run()
        fun update(tasks: Tasks<Task>) { tasks.run = ::trace }
        "#
    ));
    rejects(
        &format!("{declarations} fun read(tasks: Tasks<Task>): Int !{{}} = tasks.run()"),
        "does not cover",
    );
    rejects(
        &format!("{declarations} fun write(tasks: Tasks<Task>) {{ tasks.run = ::other }}"),
        "does not satisfy the required effect contract",
    );
}

#[test]
fn local_class_reads_the_original_captured_callback_contract() {
    accepts(
        "fun invoke(f: () -> Int !{}): Int !{} {
            class Local { fun read(): Int = f() }
            return Local().read()
        }",
    );
}
