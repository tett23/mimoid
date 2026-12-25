//! ADR 0307: an expression or pattern that the frontend cannot lower is an error, and in the
//! embedded standard library it stops the program where it runs.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{
    assert_e2e_stops_after, assert_e2e_without_and_with_optimization,
};
use std::path::Path;

fn compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("main.kk"), source)])
}

const EFFECT: &str = "effect ask\n  ctl ask(n : int) : int\n\n";

#[test]
fn adr0307_i1_an_expression_without_a_lowering_is_an_error() {
    for (body, at, rule) in [
        (
            "  val r = handle({ ask(1) })\n    ctl ask(n) resume(n)\n  println(r)\n",
            "5:11",
            "HandlerExpr",
        ),
        (
            "  val h = handler\n    ctl ask(n) resume(n)\n  println(h(fn() ask(1)))\n",
            "5:11",
            "HandlerExpr",
        ),
        (
            "  with handle({ ask(1) })\n    ctl ask(n) resume(n)\n  1\n",
            "5:3",
            "WithStat",
        ),
        ("  val x = ({ 1 })\n  println(2)\n", "5:12", "Block"),
        ("  println((val x = 1 in x))\n", "5:12", "ValExpr"),
        (
            "  val c = ctx Cons(1, hole)\n  println(2)\n",
            "5:11",
            "Atom",
        ),
        ("  with try fn(e) 1\n  2\n", "5:3", "WithStat"),
        (
            "  with x <- [1, 2].foreach\n  println(x)\n",
            "5:3",
            "WithStat",
        ),
        (
            "  with handler\n    return(x) x + 1\n    final ctl throw-exn(e) 0\n  1\n",
            "5:3",
            "WithStat",
        ),
        (
            "  with handler\n    finally { println(\"end\") }\n    ctl ask(n) resume(n)\n  ask(1)\n",
            "6:5",
            "HandlerOpX",
        ),
    ] {
        let error = compile(&format!("{EFFECT}fun main()\n{body}")).expect_err(body);
        assert_eq!(
            error,
            format!("main.kk:{at}: unsupported expression `{rule}`"),
            "{body}"
        );
    }
}

#[test]
fn adr0307_i1_a_pattern_without_a_lowering_is_an_error() {
    for (pattern, at, rule) in [
        ("[]", "6:5", "PatAtom"),
        ("[a, b]", "6:5", "PatAtom"),
        ("Cons([], _)", "6:10", "PatAtom"),
        ("Cons(tail = t, head = h)", "6:10", "NamedPattern"),
    ] {
        let source = format!("\n\n\nfun main()\n  match [[1]]\n    {pattern} -> 1\n    _ -> 2\n");
        let error = compile(&source).expect_err(pattern);
        assert_eq!(
            error,
            format!("main.kk:{at}: unsupported pattern `{rule}`"),
            "{pattern}"
        );
    }
}

/// The expected output is that of Koka 3.2.9.
#[test]
fn adr0307_i4_a_float_pattern_matches_equal_numbers() {
    let source = r#"import std/num/float64

fun name(x : float64) : string
  match x
    1.5 -> "a"
    -2.5 -> "b"
    0.0 -> "z"
    _ -> "other"

fun main()
  [1.5, -2.5, 2.5, -0.0, 0.0 / 0.0].foreach(fn(x) println(name(x)))
  match (1, 2.5)
    (1, 1.5) -> println("no")
    (1, 2.5) -> println("yes")
    _ -> println("none")
"#;
    let mods = compile(source).expect("compile");
    assert_e2e_without_and_with_optimization(&mods, "a\nb\nother\nz\nother\nyes\n");
}

/// The expected output is that of Koka 3.2.9.
#[test]
fn adr0307_i5_unit_and_wildcard_keep_their_meaning() {
    let source = r#"fun nothing()
  ()

fun unit-name(u : ()) : string
  match u
    () -> "unit"

fun main()
  println(unit-name(nothing()))
  if False then println("no")
  match (1, 2)
    (_, b) -> println(b)
"#;
    let mods = compile(source).expect("compile");
    assert_e2e_without_and_with_optimization(&mods, "unit\n2\n");
}

/// The expected output is that of Koka 3.2.9.
#[test]
fn adr0307_i4_a_final_operation_of_a_user_effect_leaves_its_handler() {
    let source = r#"effect stop
  final ctl stop(n : int) : a

fun with-stop(f : () -> <stop,console|e> int) : <console|e> int
  with final ctl stop(n) n + 100
  f()

fun main()
  println(with-stop(fn() { println("a"); stop(1); println("b"); 2 }))
  println(with-stop(fn() 3))
"#;
    let mods = compile(source).expect("compile");
    assert_e2e_without_and_with_optimization(&mods, "a\n101\n3\n");
}

/// The expected output is that of Koka 3.2.9.
#[test]
fn adr0307_i5_a_return_clause_maps_the_result() {
    let source = r#"effect ask
  ctl ask(n : int) : int

fun tight(f : () -> <ask|e> int) : e int
  with handler
    return(x) x + 100
    ctl ask(n) resume(n + 1)
  f()

fun loose(f : () -> <ask|e> int) : e int
  with handler
    ctl ask(n) -1
    return (x) x + 200
  f()

fun main()
  println(tight(fn() ask(1) + 10))
  println(loose(fn() ask(1) + 10))
  println(loose(fn() 5))
"#;
    let mods = compile(source).expect("compile");
    assert_e2e_without_and_with_optimization(&mods, "112\n-1\n205\n");
}

/// `partition` builds its lists with `ctx`. The unit tests in `lower.rs` stay valid when that
/// is lowered.
#[test]
fn adr0307_i2_i3_the_standard_library_stops_where_it_runs() {
    let unused = compile("fun main()\n  println([1, 2].map(fn(x) x + 1).sum)\n").expect("compile");
    assert_e2e_without_and_with_optimization(&unused, "5\n");
    let used = compile(
        "fun main()\n  println(\"a\")\n  try(fn(e) println(\"caught\"))\n    println([1, 2].partition(fn(x) x > 1).fst.sum)\n",
    )
    .expect("compile");
    assert_e2e_stops_after(
        &used,
        "a\nstd/core/list.kk:338:27: unsupported expression `Atom`\n",
    );
}
