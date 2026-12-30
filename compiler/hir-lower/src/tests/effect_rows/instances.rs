use super::*;

const INPUT: &str = r#"
effect Disk
class Failure : Throwable()
fun read() !{Disk, Throw<Failure>} { throw Failure() }
fun pure() {}
"#;

const INTERFACE: &str = r#"
interface Action { public fun run() }
class Done : Action { public override fun run() {} }
class Work : Action { public override fun run() { read() } }
fun call(action: Action) { action.run() }
fun relay(action: Action): Action = action
"#;

#[test]
fn unannotated_slot_is_bound_by_the_value() {
    let src = format!("{INPUT}{INTERFACE}");
    accepts(&format!(
        "{src} fun ok() !{{}} {{ val a: Action = Done(); call(relay(a)) }}"
    ));
    accepts(&format!(
        "{src} fun ok() !{{Disk,Throw<Failure>}} {{ call(Work()) }}"
    ));
    rejects(&format!("{src} fun bad() !{{}} {{ call(Work()) }}"), "Disk");
    rejects(
        &format!(
            "{src} fun mixed(flag:Boolean) !{{}} {{ val a: Action = if(flag) Done() else Work(); call(a) }}"
        ),
        "Disk",
    );
}

#[test]
fn distinct_slots_and_bound_references_use_receiver_rows() {
    let src=format!("{INPUT}
        interface Pair {{public fun first(); public fun second()}}
        class Both : Pair {{public override fun first() {{}}; public override fun second() {{read()}}}}
        fun first(p:Pair) = p::first
        fun second(p:Pair) = p::second
    ");
    accepts(&format!("{src} fun ok() !{{}} {{ first(Both())() }}"));
    rejects(
        &format!("{src} fun bad() !{{}} {{ second(Both())() }}"),
        "Disk",
    );
}

const BUTTON: &str = r#"
class Button(val action: () -> Unit) {
    fun click() = action()
}
fun makeButton(action: () -> Unit): Button = Button(action)
fun press(button: Button) { button.click() }
"#;

#[test]
fn instance_rows_survive_factories_and_getters() {
    let src = format!("{INPUT}{BUTTON}");
    accepts(&format!(
        "{src} fun ok() !{{}} {{ val unused = Button(::read); press(makeButton(::pure)) }}"
    ));
    accepts(&format!(
        "{src} fun ok() !{{Disk,Throw<Failure>}} {{ press(makeButton(::read)) }}"
    ));
    for call in [
        "press(makeButton(::read))",
        "Button(::read).action()",
        "Button(::read).click()",
    ] {
        rejects(&format!("{src} fun bad() !{{}} {{ {call} }}"), "Disk");
    }
}

#[test]
fn nominal_inputs_transfer_associated_rows_to_the_outer_instance() {
    let src = format!(
        "{INPUT}{INTERFACE}
        class Loader(val source: Action) {{ fun perform() {{ source.run() }} }}
        fun from(a: Action): Loader = Loader(a)
    "
    );
    accepts(&format!(
        "{src} fun ok() !{{}} {{ from(Done()).perform() }}"
    ));
    rejects(
        &format!("{src} fun bad() !{{}} {{ from(Work()).perform() }}"),
        "Disk",
    );
}

#[test]
fn explicit_ordinary_callback_type_keeps_initializer_row() {
    let src = format!(
        "{INPUT}
        class Panel {{
            private val save: () -> Unit = {{ read() }}
            private val skip: () -> Unit = {{ pure() }}
            fun ok() !{{}} {{ skip() }}
            fun work() !{{Disk,Throw<Failure>}} {{ save() }}
        }}"
    );
    accepts(&src);
    rejects(
        &src.replace("fun work() !{Disk,Throw<Failure>}", "fun work() !{}"),
        "Disk",
    );
    rejects(
        &src.replace("val save: () -> Unit", "val save: () -> Unit !{}"),
        "does not satisfy",
    );
}

#[test]
fn all_private_writers_contribute_even_when_declared_after_the_read() {
    let src = format!(
        "{INPUT}
        class Control {{
          private var action: () -> Unit = {{ pure() }}
          fun run() {{ action() }}
          fun reset() {{ action = {{ pure() }} }}
          fun save() {{ action = {{ read() }} }}
        }}
    "
    );
    accepts(&format!(
        "{src} fun ok() !{{Disk,Throw<Failure>}} {{ Control().run() }}"
    ));
    rejects(
        &format!("{src} fun bad() !{{}} {{ Control().run() }}"),
        "Disk",
    );
    rejects(
        &format!(
            "{} fun bad() !{{Disk,Throw<Failure>}} {{ Control().run() }}",
            src.replace("private var", "public var")
        ),
        "does not cover",
    );
}

#[test]
fn fixed_callback_permissions_limit_construction_without_widening_the_call() {
    let src = format!(
        "{INPUT}
        fun consume(action: () -> Unit !{{Throw<Failure>}}) {{}}
        class Panel(private val onSave: () -> Unit) {{
          fun register() {{ consume(onSave) }}
          fun save() {{ onSave() }}
        }}
    "
    );
    accepts(&format!("{src} fun ok() !{{}} {{ Panel(::pure).save() }}"));
    accepts(&format!(
        "{src} fun fail() !{{Throw<Failure>}} {{ Panel {{ throw Failure() }}.save() }}"
    ));
    rejects(&format!("{src} fun bad(): Panel = Panel(::read)"), "Disk");
}

#[test]
fn erased_sources_cannot_recover_a_pure_instance() {
    let src = format!(
        "{INPUT}{INTERFACE}
        fun forget(value: Any): Action = value as Action
        fun checked(value: Any) !{{}} {{
            try {{ call(forget(value)) }} catch (_: Throwable) {{}}
        }}"
    );
    rejects(&src, "does not cover");
}

#[test]
fn later_writes_supply_the_optional_payload_and_do_not_escape_as_an_empty_row() {
    let src = format!(
        "{INPUT}
        class Control {{
          private var action: (() -> Unit)? = None
          fun run() {{ when (action) {{
               case Some(val callback) -> callback()
               case None -> {{}}
          }} }}
          fun install() {{ action = Some {{ read() }} }}
          fun clear() {{ action = None }}
        }}"
    );
    accepts(&format!(
        "{src} fun ok() !{{Disk,Throw<Failure>}} {{ Control().run() }}"
    ));
    rejects(
        &format!("{src} fun bad() !{{}} {{ Control().run() }}"),
        "Disk",
    );
}

#[test]
fn ordinary_type_annotations_do_not_disable_alias_or_explicit_contracts() {
    let src = format!(
        "{INPUT}
        typealias Safe = () -> Unit !{{}}
        class Bad {{ private val action: Safe = {{ read() }} }}"
    );
    rejects(&src, "does not satisfy");
}

#[test]
fn inherited_slots_preserve_each_effect_and_do_not_depend_on_use_order() {
    let src = format!(
        "{INPUT}
        interface Parent {{public fun first()}}
        interface Child : Parent {{public fun second()}}
        class Both : Child {{
            public override fun first() {{ read() }}
            public override fun second() {{}}
        }}
        fun first(c: Child) {{ c.first() }}
        fun second(c: Child) {{ c.second() }}
    "
    );
    accepts(&format!("{src} fun ok() !{{}} {{ second(Both()) }}"));
    accepts(&format!(
        "{src} fun ok() !{{Disk,Throw<Failure>}} {{ first(Both()) }}"
    ));
    rejects(
        &format!("{src} fun bad() !{{}} {{ first(Both()) }}"),
        "Disk",
    );
}

#[test]
fn explicit_slot_never_narrows_to_its_only_implementation() {
    let src = format!(
        "{INPUT}
        interface Action {{ public fun run() !{{Disk}} }}
        class Pure : Action {{ public override fun run() {{}} }}
        fun call(a: Action) {{ a.run() }}
    "
    );
    rejects(&format!("{src} fun bad() !{{}} {{ call(Pure()) }}"), "Disk");
}

#[test]
fn recursive_forwarding_preserves_the_input_slot() {
    let src = format!(
        "{INPUT}{INTERFACE}
        fun recurse(x: Action, flag: Boolean) {{
            if(flag) recurse(x, false) else call(x)
        }}
    "
    );
    accepts(&format!("{src} fun ok() !{{}} {{ recurse(Done(),true) }}"));
    rejects(
        &format!("{src} fun bad() !{{}} {{ recurse(Work(),true) }}"),
        "Disk",
    );
}

#[test]
fn constructor_input_can_be_saved_in_an_explicitly_typed_body_property() {
    let src = format!(
        "{INPUT}
        class Stored(action: () -> Unit) {{
            private val saved: () -> Unit = action
            fun run() {{ saved() }}
        }}"
    );
    accepts(&format!("{src} fun ok() !{{}} {{ Stored(::pure).run() }}"));
    rejects(
        &format!("{src} fun bad() !{{}} {{ Stored(::read).run() }}"),
        "Disk",
    );
}

#[test]
fn interface_conversion_composes_with_stored_callback() {
    let src = format!(
        "{INPUT}{INTERFACE}
        class Forward(val action: () -> Unit): Action {{
            public override fun run() {{ action() }}
        }}"
    );
    accepts(&format!("{src} fun ok() !{{}} {{ call(Forward(::pure)) }}"));
    rejects(
        &format!("{src} fun bad() !{{}} {{ call(Forward(::read)) }}"),
        "Disk",
    );
}

#[test]
fn instance_input_must_meet_every_fixed_use() {
    let src = format!(
        "{INPUT}
        fun acceptsDisk(action: () -> Unit !{{Disk}}) {{}}
        fun acceptsThrow(action: () -> Unit !{{Throw<Failure>}}) {{}}
        class Panel(private val onSave: () -> Unit) {{
            fun register() {{ acceptsDisk(onSave); acceptsThrow(onSave) }}
        }}
        fun disk() !{{Disk}} {{}}
    "
    );
    accepts(&format!("{src} fun ok():Panel = Panel(::pure)"));
    rejects(&format!("{src} fun bad():Panel = Panel(::disk)"), "Disk");
    rejects(
        &format!("{src} fun bad():Panel = Panel {{ throw Failure() }}"),
        "Throw<Failure>",
    );
}

#[test]
fn a_required_marker_crosses_both_value_boundaries() {
    let src = format!(
        "{BUTTON}
        required effect Session
        fun write() !{{Session}} {{}}
        interface Action {{ public fun run() }}
        class Save(val button: Button): Action {{
            public override fun run() {{ button.click() }}
        }}
        fun call(a: Action) {{ a.run() }}
    "
    );
    accepts(&format!(
        "{src} fun ok() !{{Session}} {{ call(Save(Button(::write))) }}"
    ));
    rejects(
        &format!("{src} fun bad() !{{}} {{ call(Save(Button(::write))) }}"),
        "Session",
    );
}

#[test]
fn virtual_result_is_normal_even_for_an_implementation_that_only_throws() {
    let src = format!(
        "{INPUT}{INTERFACE}
        effect After
        fun after() !{{After}} {{}}
        fun forward(a: Action) {{ a.run(); after() }}
    "
    );
    rejects(
        &format!("{src} fun bad() !{{Disk,Throw<Failure>}} {{ forward(Work()) }}"),
        "After",
    );
}

#[test]
fn catch_uses_the_actual_callback_row_in_a_stored_instance() {
    let src = format!(
        "{INPUT}{BUTTON}
        class Replacement : Throwable()
        fun wrapped(button: Button) {{
            try {{ button.click() }} catch (_: Failure) {{ throw Replacement() }}
        }}
    "
    );
    accepts(&format!(
        "{src} fun ok() !{{}} {{ wrapped(Button(::pure)) }}"
    ));
    accepts(&format!(
        "{src} fun work() !{{Disk,Throw<Replacement>}} {{ wrapped(Button(::read)) }}"
    ));
    rejects(
        &format!("{src} fun bad() !{{Disk}} {{ wrapped(Button(::read)) }}"),
        "Replacement",
    );
}
