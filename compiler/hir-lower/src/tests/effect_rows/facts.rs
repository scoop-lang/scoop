//! Traps are discharged at individual, typed operations.
use super::{RequestedConeKind, accepts, lower};

fn rejects(source: &str, trap: &str) {
    let errors = lower(source, RequestedConeKind::Library, |_| {}).unwrap_err();
    let expected = format!("Throw<{trap}>");
    assert!(
        errors
            .iter()
            .any(|e| e.message.contains("does not cover") && e.message.contains(&expected)),
        "{errors:#?}\n{source}"
    );
}

#[test]
fn branches_and_short_circuits_refine_integer_operands() {
    accepts(
        r#"
        fun div(n: Int, d: Int): Int !{} {
            if (d == 0) return 0
            return n / d + n % d
        }
        fun rem(n: Int, d: Int): Boolean !{} = d != 0 && n % d == 0
        fun alternate(n: Int, d: Int): Boolean !{} = d == 0 || n / d == 0
        fun nonzero(x: Int): Int !{} = if (0 < x) 1 / x else 0
        fun copies(x: Int): Int !{} {
            val ready = x != 0
            if (!ready) return 0
            val copy = x
            return 1 / copy
        }
        fun both(x: Int, flag: Boolean): Int !{} {
            if (flag) { if (x == 0) return 0 }
            else { if (x == 0) return 1 }
            return 4 / x
        }
    "#,
    );
    for source in [
        "fun bad(n: Int, d: Int): Int !{} = if (d == 0) n / d else 0",
        "fun bad(n: Int, d: Int): Boolean !{} = d != 0 || n / d == 0",
        "fun bad(n: Int, d: Int): Int !{} { if (n == 0 && d == 0) return 1; return n / d }",
        "fun bad(n: Int): Int !{} { var d = n; if (d == 0) return 0; d = 0; return n / d }",
        "fun bad(n: Int): Int !{} { var d = n; val good = d != 0; d = 0; return if (good) 2 / d else 0 }",
    ] {
        rejects(source, "ArithmeticException");
    }
}

#[test]
fn bounds_require_both_inequalities_on_the_same_array() {
    accepts(
        r#"
        fun read(a: Array<Int>, i: Long): Int !{} =
            if (0L <= i && i < a.size) a[i] else 0
        fun head(a: Array<Int>): Int !{} {
            if (a.size <= 0L) return 0
            return a[0L]
        }
        fun write(a: MutableArray<Int>, i: Long) !{} {
            if (i < 0L || i >= a.size) return
            a[i] = a[i] + 1
        }
        fun all(a: Array<Int>, i: Long): Boolean !{} =
            0L <= i && i < a.size && a[i] > 0
    "#,
    );
    for source in [
        "fun bad(a: Array<Int>, i: Long): Int !{} = if (i < a.size) a[i] else 0",
        "fun bad(a: Array<Int>, i: Long): Int !{} = if (0L <= i && i <= a.size) a[i] else 0",
        "fun bad(a: Array<Int>, b: Array<Int>): Int !{} = if (a.size > 0L) b[0L] else 0",
        "fun bad(a: MutableArray<Int>, i: Long) !{} { if (i >= 0L) a[i] = 0 }",
    ] {
        rejects(source, "IndexOutOfBoundsException");
    }
}

#[test]
fn some_patterns_and_runtime_type_checks_match_the_operand() {
    accepts(
        r#"
        fun read(x: Int?): Int !{} = when (x) {
            case Some(_) -> x!!
            case None -> 0
        }
        fun guarded(x: Int?): Int !{} {
            when (x) {
                case None -> return 0
                case Some(_) -> {}
            }
            return x!!
        }
        fun cast(x: Any): String !{} {
            if (!(x is String)) return ""
            return x as String
        }
    "#,
    );
    rejects(
        "fun bad(x: Int?, y: Int?): Int !{} = when (x) { case Some(_) -> y!!; case None -> 0 }",
        "UnwrapException",
    );
    rejects(
        "fun bad(x: Any, y: Any): String !{} = if (x is String) y as String else \"\"",
        "ClassCastException",
    );
}

#[test]
fn calls_loop_edges_and_cleanup_do_not_inherit_stale_proofs() {
    accepts(
        r#"
        fun bounded(x: Int): Int !{} {
            var d = x
            while (d != 0) {
                val q = 8 / d
                if (q == 0) break
                d = d - 1
            }
            return 1
        }
        fun safe(x: Int): Int !{} {
            if (x == 0) return 0
            try { return 8 / x }
            catch (_: ArithmeticException) { throw Throwable() }
            finally { val ignored = 9 / x }
        }
    "#,
    );
    for source in [
        "fun bad(n: Int, f: () -> Unit !{}): Int !{} { var d = n; if (d == 0) return 0; f(); return 5 / d }",
        "fun bad(n: Int, flag: Boolean): Int !{} { var d = n; if (d == 0) return 0; while (flag) { val q = 1 / d; d = 0 }; return d }",
        "fun bad(n: Int): Int !{} { try { if (n == 0) return 0 } finally { val q = 2 / n }; return n }",
        "fun bad(n: Int, d: Int): Int !{} { if (n == 0) return 0; return (3 / d) / n }",
    ] {
        rejects(source, "ArithmeticException");
    }
}

#[test]
fn option_evidence_is_tied_to_the_tested_outer_tag() {
    accepts(
        r#"
        fun checked(x: Int?): Int !{} = if (x != None) x!! else 0
        fun checkedOtherSide(x: Int?): Int !{} {
            if (None == x) return 0
            return x!!
        }
        fun nested(x: Int??): Int? !{} = if (x == None) None else x!!
    "#,
    );
    for source in [
        "fun bad(x: Int?): Int !{} = if (x != Some(0)) x!! else 0",
        "fun bad(x: Int??): Int !{} = if (x != None) x!!!! else 0",
        "fun bad(x: Int?): Int !{} = if (x == None) x!! else 0",
        "fun bad(x: Int?): Int !{} { var copy = x; if (copy == None) return 0; copy = None; return copy!! }",
        "val Option<Int>.isSome: Boolean get() = true\nfun bad(x: Int?): Int !{} = if (x.isSome) x!! else 0",
        "class Flag(val x: Int?) { operator fun equals(other: Flag): Boolean = false }\nfun bad(x: Int?): Int !{} = if (Flag(x) != Flag(None)) x!! else 0",
    ] {
        rejects(source, "UnwrapException");
    }
}

#[test]
fn ordinary_calls_do_not_supply_proofs_or_erase_other_failures() {
    for source in [
        "fun bad(x: Int, f: () -> Boolean !{}): Int !{} { var d = x; if (d != 0 && f()) return 2 / d; return 0 }",
        "suspend fun bad(x: Int, f: suspend () -> Unit !{}): Int !{} { var d = x; if (d == 0) return 0; f(); return 5 / d }",
        "fun bad(x: Int): Int !{} { if (x != 0) { val q = 10 / x; throw ArithmeticException() }; return 0 }",
        "fun bad(x: Int, f: () -> Int !{Throw<ArithmeticException>}): Int !{} = if (x == 0) 0 else f() / x",
    ] {
        rejects(source, "ArithmeticException");
    }
    rejects(
        "fun bad(a: Array<Int>, b: Array<Int>, i: Long): Int !{} = if (0L <= i && i < a.size) b[i] else 0",
        "IndexOutOfBoundsException",
    );
    rejects(
        "fun bad(a: Array<Int>, b: Array<Int>): Int !{} { var copy = a; if (copy.size <= 0L) return 0; copy = b; return copy[0L] }",
        "IndexOutOfBoundsException",
    );
}

#[test]
fn split_initializer_and_argument_tails_use_their_own_prefixes() {
    accepts(
        r#"
        open class Base(val number: Int)
        class Child() !{} : Base(9 / 3) {
            val half: Int = 12 / 2
        }
        fun half(n: Int, d: Int = 4 / 2): Int !{} = if (d == 0) 0 else n / d
        fun call(): Int !{} = half(8)
    "#,
    );
    rejects(
        "class Bad(val d: Int) !{} { val result: Int = 4 / d }",
        "ArithmeticException",
    );
}
