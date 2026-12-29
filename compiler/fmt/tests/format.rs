mod support;
use support::checked;

#[test]
fn declarations_and_blocks() {
    assert_eq!(
        checked("fun add(a:Int,b:Int):Int {return a+b}"),
        "fun add(a: Int, b: Int): Int {\n    return a + b\n}\n"
    );
    assert_eq!(
        checked("package example\nimport a.B\nimport c.D\nfun f(){}\nfun g(){}"),
        "package example\n\nimport a.B\nimport c.D\n\nfun f() {}\n\nfun g() {}\n"
    );
    assert_eq!(checked(" \t\r\n"), "");
}

#[test]
fn kotlin_operator_and_colon_spacing() {
    assert_eq!(
        checked("fun f(n:Int){for(i in 0 .. n){ take(i ..< n) }\nval valid=1 in 0 .. n && n>0}"),
        "fun f(n: Int) {\n    for (i in 0..n) {\n        take(i..<n)\n    }\n    val valid = 1 in 0..n && n > 0\n}\n"
    );
    assert_eq!(
        checked(
            "class C<T:Bound>(val x:T):Base(), Face where T:Other {\nconstructor(x:T,y:Int):this(x){}\nval a=object:Face{}\nfun f(cb:(Int)->Int):T=x\n}"
        ),
        "class C<T : Bound>(val x: T) : Base(), Face where T : Other {\n    constructor(x: T, y: Int) : this(x) {}\n    val a = object : Face {}\n    fun f(cb: (Int) -> Int): T = x\n}\n"
    );
    let formatted = checked(
        "fun f() = veryLongValueNameFromTheFirstInput in 0 .. veryLongLimitFromTheSecondInput && anotherVeryLongCondition",
    );
    assert!(formatted.contains("0..veryLongLimitFromTheSecondInput"));
}

#[test]
fn annotation_spacing_and_groups() {
    for (source, expected) in [
        ("@Test  fun f(){}", "@Test fun f() {}\n"),
        ("@Test\nfun f(){}", "@Test\nfun f() {}\n"),
        (
            "@First @Second public fun f()=1",
            "@First @Second\npublic fun f() = 1\n",
        ),
        (
            "@First @With(1) @Second fun f(){}",
            "@First\n@With(1)\n@Second\nfun f() {}\n",
        ),
        (
            "class C(@field : Tag val x:Int){ @get: Tag val y=1 }",
            "class C(@field:Tag val x: Int) {\n    @get:Tag val y = 1\n}\n",
        ),
    ] {
        assert_eq!(checked(source), expected);
    }
}

#[test]
fn whitespace_sensitive_expressions() {
    for source in [
        "fun f(){ return\n value\n call\n (x)\n array\n [1,2]\n array[0] }",
        "fun f(){ val x=- -1; val y=+ +2; val z=!!flag; a++; --a; val v=a!!; val b=v !is T; val c=v as? T }",
        "fun f(){ outer@ while(true){return@outer value} }",
        "fun f(){ if(a) if(b) foo() else bar()\n do call() while(ready) }",
        "fun <T> f(a: Box<T?>): Box<Box<T>> = call<T>(a)",
        "fun f(){ val x=thing.{a:1,b:2}; val y=items[0,1]; call(*items) { x -> x+1 } }",
        "fun f(){ when(x) { 1 -> yes()\n 2 -> no()\n else -> other() } }",
        "fun f(){ when(x) { case Some(val x)->x\ncase val whole->whole } }",
        "fun f(){ when(x) { case Box{val item,other:val next}->item\ncase (val x,_)->x } }",
    ] {
        checked(source);
    }
}

#[test]
fn comments_strings_and_newlines_are_verbatim() {
    for source in [
        "#!/usr/bin/env scoop\n/// doc\n@Tag public fun f(){ // tail\n val s=\"a  b\"\n /** unattached */ s\n }\n/** eof */",
        "fun f(){ val s=\"\"\"a\r\n  b\n c\"\"\"; val t=f\"text ${1+2} tail\" }",
        "fun f() = f\"${a}${b}\"",
        "/** comment\r\n  * raw\n*/\nfun f(){return 1}\n",
        "fun f(){\r\nreturn 1\r\n}\r\n",
        "fun f(){\nreturn 1\r\n}\n",
    ] {
        checked(source);
    }
}

#[test]
fn kotlin_plain_line_comment_spacing() {
    assert_eq!(
        checked(
            "//! dep: scoop:scoop.json:0.1.0\n//中文 说明\n///docs\nfun f(){\nwork()//retry   later\n//  preformatted\n//&delimiter\n/*raw text*/\n}"
        ),
        "//! dep: scoop:scoop.json:0.1.0\n// 中文 说明\n///docs\nfun f() {\n    work() // retry   later\n    //  preformatted\n    //&delimiter\n    /*raw text*/\n}\n"
    );
}

#[test]
fn lists_break_at_unicode_scalar_width() {
    let name = "参数".repeat(10);
    let source = format!("fun f({name}: Int, {name}b: Int, {name}c: Int) {{}}");
    let formatted = checked(&source);
    assert_eq!(formatted.lines().count(), 1, "{formatted}");
    let source = format!("fun longer({name}: Int, {name}b: Int, {name}c: Int, {name}d: Int) {{}}");
    let formatted = checked(&source);
    assert!(formatted.contains("(\n    "), "{formatted}");
    assert!(formatted.contains("\n) {}"), "{formatted}");
}

#[test]
fn multiline_parameters_and_argument_groups() {
    assert_eq!(
        checked("fun f(\na:Int,b:Int\n){\nplot(x=10,y=10,\nwidth=100,height=100,\nfill=true)\n}"),
        "fun f(\n    a: Int,\n    b: Int\n) {\n    plot(\n        x = 10, y = 10,\n        width = 100, height = 100,\n        fill = true\n    )\n}\n"
    );
    assert_eq!(
        checked(
            "fun f() {\ncall(\nfirstCoordinateWithALongDescriptiveName, secondCoordinateWithAnEvenLongerDescriptiveNameThanTheFirst,\nthird)\n}"
        ),
        "fun f() {\n    call(\n        firstCoordinateWithALongDescriptiveName,\n        secondCoordinateWithAnEvenLongerDescriptiveNameThanTheFirst,\n        third\n    )\n}\n"
    );
}

#[test]
fn multiline_supertypes_and_constraints() {
    assert_eq!(
        checked("class C : Base(),\nFirst,\nSecond {}"),
        "class C : Base(),\n    First,\n    Second {}\n"
    );
    assert_eq!(
        checked(
            "class Implementor : FirstTypeNameThatIsVeryLongIndeed(), SecondTypeNameThatIsJustAsLongAsFirstType, ThirdTypeNameThatIsQuiteLongToo {}"
        ),
        "class Implementor :\n    FirstTypeNameThatIsVeryLongIndeed(),\n    SecondTypeNameThatIsJustAsLongAsFirstType,\n    ThirdTypeNameThatIsQuiteLongToo {}\n"
    );
    assert_eq!(
        checked("fun <T> f(x:T):T where T:First,\nT:Second=x"),
        "fun <T> f(x: T): T\n    where T : First,\n          T : Second = x\n"
    );
    assert_eq!(
        checked("class Box<T>\n: First, Second\nwhere T:Reference {}"),
        "class Box<T> : First, Second\n    where T : Reference {}\n"
    );
}

#[test]
fn callable_bodies_annotations_and_control_layout() {
    for (source, expected) in [
        ("fun f()=apply {x->x+1}", "fun f() = apply { x -> x + 1 }\n"),
        (
            "fun f(){if(x)call() else other()}",
            "fun f() {\n    if (x) call() else other()\n}\n",
        ),
        (
            "fun f(){when(x){1->a()\nelse->b()}}",
            "fun f() {\n    when (x) {\n        1 -> a()\n        else -> b()\n    }\n}\n",
        ),
        ("fun f(){return\n  1}", "fun f() {\n    return\n    1\n}\n"),
        ("fun f() =\n 1+2", "fun f() = 1 + 2\n"),
    ] {
        assert_eq!(checked(source), expected);
    }
}

#[test]
fn kotlin_control_braces_and_clauses() {
    assert_eq!(
        checked(
            "fun f()\n{\nif (ok)\n{ first() }\nelse\nif (ready)\n{ second() }\nelse\n{ third() }\ntry\n{ first() }\ncatch(e: Error)\n{ second() }\nfinally\n{ done() }\ndo\n{ first() }\nwhile (ok)\n}"
        ),
        "fun f() {\n    if (ok) {\n        first()\n    } else if (ready) {\n        second()\n    } else {\n        third()\n    }\n    try {\n        first()\n    } catch (e: Error) {\n        second()\n    } finally {\n        done()\n    }\n    do {\n        first()\n    } while (ok)\n}\n"
    );
    assert_eq!(
        checked("fun f() {\nif (ok) // wait\nact()\nelse stop()\n}\nfun g() { catch(1) }"),
        "fun f() {\n    if (ok) // wait\n        act()\n    else\n        stop()\n}\n\nfun g() {\n    catch(1)\n}\n"
    );
}

#[test]
fn kotlin_short_if_and_multiline_condition() {
    assert_eq!(
        checked("fun choose(ok:Boolean)=if (ok) 1 else 2"),
        "fun choose(ok: Boolean) = if (ok) 1 else 2\n"
    );
    assert_eq!(
        checked(
            "fun f() { if (firstLongConditionThatMustBeChecked && secondLongConditionThatMustBeChecked && thirdLongConditionThatMustBeChecked) { work() } }"
        ),
        "fun f() {\n    if (firstLongConditionThatMustBeChecked &&\n        secondLongConditionThatMustBeChecked &&\n        thirdLongConditionThatMustBeChecked\n    ) {\n        work()\n    }\n}\n"
    );
}

#[test]
fn kotlin_when_branch_continuations() {
    assert_eq!(
        checked("fun f(){when(x){ first -> start()\nsecond ->\n{ work() }\nelse ->\n finish()\n}}"),
        "fun f() {\n    when (x) {\n        first -> start()\n\n        second -> {\n            work()\n        }\n\n        else -> finish()\n    }\n}\n"
    );
    let handler = "handler".repeat(12);
    assert_eq!(
        checked(&format!(
            "fun f() {{ when (x) {{ alpha -> // comment\n short()\nbeta -> {handler}()\nelse -> fallback()\n}} }}"
        )),
        format!(
            "fun f() {{\n    when (x) {{\n        alpha -> // comment\n            short()\n        beta ->\n            {handler}()\n        else -> fallback()\n    }}\n}}\n"
        )
    );
}

#[test]
fn kotlin_chained_call_continuations() {
    assert_eq!(
        checked("fun f(){ return api.\nread()?.decode() }\nval value = api\n.read()\n?.decode()"),
        "fun f() {\n    return api\n        .read()\n        ?.decode()\n}\n\nval value = api\n    .read()\n    ?.decode()\n"
    );
    assert_eq!(
        checked(
            "fun f(){ return connection.obtainAVeryLongFirstMethodName().obtainAVeryLongSecondMethodName().obtainAVeryLongThirdMethodName() }"
        ),
        "fun f() {\n    return connection\n        .obtainAVeryLongFirstMethodName()\n        .obtainAVeryLongSecondMethodName()\n        .obtainAVeryLongThirdMethodName()\n}\n"
    );
    assert_eq!(
        checked("fun f()=cell.{value:1}.read()"),
        "fun f() = cell.{value: 1}.read()\n"
    );
}

#[test]
fn expression_heads_stay_after_equals_when_the_first_line_fits() {
    assert_eq!(
        checked("fun f()=when(x){1->first()\nelse->other()}\nval value=setup{first();second()}"),
        "fun f() = when (x) {\n    1 -> first()\n    else -> other()\n}\n\nval value = setup {\n    first();\n    second()\n}\n"
    );
    assert_eq!(
        checked(
            "fun f() = call(firstLongArgumentNameThatMakesTheCallTakeMoreThanOneLine, secondLongArgumentNameThatMakesTheCallTakeMoreThanOneLine)"
        ),
        "fun f() = call(\n    firstLongArgumentNameThatMakesTheCallTakeMoreThanOneLine,\n    secondLongArgumentNameThatMakesTheCallTakeMoreThanOneLine\n)\n"
    );
    assert_eq!(
        checked(
            "val aDescriptivePropertyNameThatLeavesInsufficientSpaceForItsInitializer=anEquallyDescriptiveInitializerName"
        ),
        "val aDescriptivePropertyNameThatLeavesInsufficientSpaceForItsInitializer =\n    anEquallyDescriptiveInitializerName\n"
    );
    let text = "x".repeat(110);
    assert_eq!(
        checked(&format!(
            "fun f() = when (ok) {{ true -> \"{text}\"\nelse -> \"\" }}"
        )),
        format!("fun f() = when (ok) {{\n    true ->\n        \"{text}\"\n    else -> \"\"\n}}\n")
    );
    assert_eq!(
        checked("fun f() = outer(inner(a=leaf(b=1)))"),
        "fun f() = outer(inner(a = leaf(b = 1)))\n"
    );
}

#[test]
fn kotlin_multiline_lambda_signatures() {
    assert_eq!(
        checked("fun f(){ run{\nx->first(x);second(x)} }"),
        "fun f() {\n    run { x ->\n        first(x);\n        second(x)\n    }\n}\n"
    );
    assert_eq!(
        checked(
            "fun f(){ run { firstParameterWithAVeryLongName: FirstArgumentType, secondParameterWithAVeryLongName: SecondArgumentType -> work() } }"
        ),
        "fun f() {\n    run {\n        firstParameterWithAVeryLongName: FirstArgumentType,\n        secondParameterWithAVeryLongName: SecondArgumentType\n        ->\n        work()\n    }\n}\n"
    );
    assert_eq!(
        checked("fun f(){ run{ -> }\n run label@{ x->first(x)// note\nsecond(x)} }"),
        "fun f() {\n    run { -> }\n    run label@{ x ->\n        first(x) // note\n        second(x)\n    }\n}\n"
    );
}

#[test]
fn kotlin_property_accessor_indentation() {
    assert_eq!(
        checked(
            "val small:Int get ()=1\nval separate:Int\nget()=2\nval complex:Int get(){work();return 3}"
        ),
        "val small: Int get() = 1\n\nval separate: Int\n    get() = 2\n\nval complex: Int\n    get() {\n        work();\n        return 3\n    }\n"
    );
    assert_eq!(
        checked(
            "class C{var value:Int=0\nget(){return field}\n/** setter */\n@Mark private set (content){field=content}\nval get:Int=get()}"
        ),
        "class C {\n    var value: Int = 0\n        get() {\n            return field\n        }\n        /** setter */\n        @Mark private set(content) {\n            field = content\n        }\n    val get: Int = get()\n}\n"
    );
    assert_eq!(
        checked("val computed = 0 get 1"),
        "val computed = 0 get 1\n"
    );
}

#[test]
fn long_expressions_and_comments_keep_grammar_boundaries() {
    for source in [
        "fun f() = veryLongValueName + anotherLongValueName + yetAnotherLongValueName + finalLongValueName + lastLongValueName",
        "fun f() = items and (if (ready) 63 else 7)",
        "fun f(a: Int, // parameter\n b: Int) { call(a, // argument\n b) }",
        "class C { fun first(){}\nfun second(){} }",
        "fun f(){ call(1,2)\nval tuple=(1,2,)\nval array=[1,2] }",
        "fun f() = apply { x -> first(x); second(x) }",
        "fun f() = apply { x -> ({ y -> x + y }) }",
        "/// first\n/** second */\nfun f(/** parameter */ value: Int) {}\n/** unbound */",
    ] {
        checked(source);
    }
    assert_eq!(
        checked("fun f(){\r\nreturn 1\r\n}\r\n"),
        "fun f() {\r\n    return 1\r\n}\r\n"
    );
}

#[test]
fn block_imports_stay_in_place_and_preserve_statement_separators() {
    for source in [
        "fun f(){import api.pick as selected;selected(); {import api.*;pick()}; selected()}",
        "fun f()=apply { x -> import api.*; x.convert() }",
        "fun f(){call();\n// local\nimport api.pick\npick()}",
    ] {
        let formatted = checked(source);
        assert!(formatted.starts_with("fun f("), "{formatted}");
        assert!(formatted.contains("import api."), "{formatted}");
    }
}

#[test]
fn effect_contracts_keep_rows_compact_and_handlers_lexical() {
    for (source, expected) in [
        (
            "public  required  effect Transaction{internal handle}",
            "public required effect Transaction { internal handle }\n",
        ),
        (
            "public effect Read < T :ref > ( T ){internal handle}",
            "public effect Read<T : ref>(T) { internal handle }\n",
        ),
        (
            "effectalias IO={Read < String >, .. common . Writes,}",
            "effectalias IO = {Read<String>, ..common.Writes,}\n",
        ),
        (
            "fun read():Int\n ! {IO}\n forbids{Blocking}=1",
            "fun read(): Int\n    !{IO}\n    forbids {Blocking} = 1\n",
        ),
        (
            "fun <effect E,T> run(f:()->T! E):T ! ( E - {IO}+{Audit} ) where Audit !in E=f()",
            "fun <effect E, T> run(f: () -> T !E): T !(E - {IO} + {Audit}) where Audit !in E = f()\n",
        ),
        (
            "using (id:Request, _:Tenant,)\nfun run()!{.. E,IO,..}forbids{Blocking}{handle (Request (id),IO,)\n{ask <Request>()}}",
            "using(id: Request, _: Tenant,)\nfun run() !{..E, IO, ..} forbids {Blocking} {\n    handle(Request(id), IO,) {\n        ask<Request>()\n    }\n}\n",
        ),
    ] {
        assert_eq!(checked(source), expected);
    }
}
