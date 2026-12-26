//! ADR 0309: the operators and the calls use the types the checker determined.
//!
//! The expected output is that of Koka 3.2.9, which rejects the programs that are errors here.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use std::path::Path;

fn compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("main.kk"), source)])
}

fn assert_prints(source: &str, expected: &str) {
    let mods = compile(source).expect("compile");
    assert_e2e_without_and_with_optimization(&mods, expected);
}

#[track_caller]
fn assert_error(source: &str, expected: &str) {
    let error = compile(source).expect_err("error");
    assert_eq!(error, format!("main.kk:{expected}"));
}

#[test]
fn adr0309_i1_operators_take_the_type_of_their_operands() {
    assert_prints(
        r#"import std/num/float64
struct pt { x : int; y : int }
fun half(x) x / 2.0
fun main()
  val m = match 1.5 { x -> x }
  println(m + 1.0)
  val r = ref(2.5)
  println(!r + 1.0)
  println(match (1.5, "a") { (u, _) -> u * 2.0 })
  var xv := 1.5
  println((match xv { y -> y }) == 1.5)
  val z = match 0.0 { y -> y }
  println(z == ~z)
  println(half(3.0))
  val p = Pt(1,2)
  println(p(y = 7, x = p.x + 1).x)
"#,
        "2.5\n3.5\n3\nTrue\nTrue\n1.5\n2\n",
    );
}

#[test]
fn adr0309_i1_operations_of_a_handler_have_types() {
    assert_prints(
        r#"import std/num/float64
effect eff
  fun ask() : int
  ctl raise(s : string) : float64

fun act() : <console,eff> float64
  println(3 + ask())
  raise("x") + 1.0

fun run()
  with handler
    fun ask() 4
    ctl raise(s)
      println(s ++ "!")
      resume(1.5)
  act()

fun main()
  println(run() + 1.0)
"#,
        "7\nx!\n3.5\n",
    );
}

#[test]
fn adr0309_i2_an_operator_without_a_type_is_an_error() {
    let error =
        compile("fun add(x, y)\n  x + y\n\nfun main()\n  println(add(1, 2))\n").expect_err("error");
    assert!(
        error.starts_with("main.kk:2:5: ambiguous name `+`"),
        "{error}"
    );
}

#[test]
fn adr0309_i3_a_type_mismatch_is_an_error() {
    let int_string = "type mismatch: expected `int`, found `string`";
    let main = |body: &str| format!("fun main()\n  {body}\n");
    assert_error(
        "fun f(x : int) : int\n  \"abc\"\n\nfun main()\n  println(f(1))\n",
        &format!("2:3: {int_string}"),
    );
    assert_error(
        &main("println(if True then 1 else \"x\")"),
        &format!("2:31: {int_string}"),
    );
    assert_error(
        &main("println([1, \"a\"].length)"),
        &format!("2:15: {int_string}"),
    );
    assert_error(
        &main("val (a, b) = 5\n  println(a + b)"),
        "2:7: type mismatch: expected `int`, found `(_, _)`",
    );
    assert_error(
        &main("println(1 + 1.5)"),
        "2:15: type mismatch: expected `int`, found `float64`",
    );
    assert_error(
        &main("fun loc(a : int) a\n  println(loc(1, 2))"),
        "3:11: type mismatch: expected `(a : int) -> int`, found `(int, int) -> _`",
    );
    assert_error(
        "effect eff\n  fun ask() : int\n\nfun main()\n  with handler\n    fun ask() \"s\"\n  println(ask() + 1)\n",
        &format!("6:15: {int_string}"),
    );
    // The handler of `try` comes first.
    assert_error(
        &main("println(try({ throw(\"x\") }, fn(e) 1))"),
        "2:11: no overload of `try` for `(() -> _, (_) -> _) -> _`",
    );
}

#[test]
fn adr0309_i5_local_functions_take_named_and_default_arguments() {
    assert_prints(
        r#"fun main()
  val k = 10
  fun loc(a : int, neg : bool = False, b : int = a + k) : int
    if neg then ~b else b
  println(loc(3))
  println(loc(3, b = 5))
  println(loc(neg = True, a = 3))
  println([1,2].map(loc).show)
  fun loc2(a : int, neg : bool)
    if neg then ~a else a
  println(loc2(3, neg = True))
  println(loc2(neg = True, a = 3))
"#,
        "13\n5\n-13\n[11,12]\n-3\n-3\n",
    );
}

#[test]
fn adr0309_i5_function_values_take_named_arguments() {
    assert_prints(
        r#"fun ap(f : (a : int, neg : bool) -> int) : int
  f(neg = True, a = 3)

fun main()
  println(ap(fn(a, neg) if neg then ~a else a))
  val f = fn(a : int, neg : bool) if neg then ~a else a
  println(f(neg = True, a = 3))
"#,
        "-3\n-3\n",
    );
}

#[test]
fn adr0309_i5_local_functions_are_generic_values() {
    assert_prints(
        r#"fun main()
  fun zero() 7
  val z = zero
  println(z() + 1)
  fun id2(x) x
  println(id2(3) + 1)
  println(id2("a") ++ "b")
  var f := (fn(x : int) x + 1)
  println(f(3))
  f := (fn(x : int) x + 2)
  println(f(3))
"#,
        "8\n4\nab\n4\n5\n",
    );
}

#[test]
fn adr0309_i5_operations_take_named_arguments() {
    assert_prints(
        r#"effect report
  fun fail(name : string, line : string, expected : string) : ()

fun main()
  with handler
    fun fail(a, b, c)
      println(a ++ b ++ c)
  fail(line = "l", name = "n", expected = "e")
  fail("m", expected = "f", line = "k")
"#,
        "nle\nmkf\n",
    );
}

#[test]
fn adr0309_i1_a_call_of_the_function_in_a_variable() {
    assert_prints(
        r#"fun main()
  var f := (fn(x : int) x + 1)
  println(f(3))
  f := (fn(x : int) x + 2)
  println(f(3))
"#,
        "4\n5\n",
    );
}

#[test]
fn adr0309_i4_existential_types_are_inferred() {
    assert_prints(
        r#"fun first(xs : list<a>) : console ()
  val r : some<a> list<a> = [1]
  println(r.head(0) + 1)

fun main()
  first(["x"])
"#,
        "2\n",
    );
}

/// The name of a function without parameters is the function, not its result.
#[test]
fn adr0309_i1_functions_without_parameters_as_operands() {
    let lib = r#"module lib
pub fun p() : console bool
  println("p called")
  True
pub fun q() : console bool
  println("q called")
  False
pub val v : bool = True
pub fun num() : int
  7
"#;
    let program = |main: &str| {
        let main = format!("import lib\n{main}");
        let sources = [(Path::new("main.kk"), &*main), (Path::new("lib.kk"), lib)];
        compile_program(&FRONTEND, &sources)
    };
    let source = r#"fun (||)( a : () -> <console|e> bool, b : () -> <console|e> bool ) : <console|e> bool
  println("user or")
  if a() then b() else False
fun (<+>)( a : () -> int, b : int ) : int
  a() * 10 + b
fun main()
  val r = p || q
  println(r)
  println(num <+> 3)
  val f = num
  println(f() + 1)
  println(v && v)
"#;
    assert_e2e_without_and_with_optimization(
        &program(source).expect("compile"),
        "user or\np called\nq called\nFalse\n73\n8\nTrue\n",
    );
    let error = program("fun main()\n  println(num + 1)\n").expect_err("error");
    assert_eq!(
        error,
        "main.kk:3:15: no overload of `(+)` for `(() -> int, int) -> _`"
    );
}

#[test]
fn adr0309_i1_functions_in_top_level_values_are_called() {
    assert_prints(
        r#"val f = fn(x : int) x + 1
val g = fn() { println("g"); 3 }
val h = if f(1) == 2 then fn(x : int, y : int) x * y else fn(x : int, y : int) x
val k = fn(s : string) s ++ "!"
fun main()
  println(f(1))
  println(g())
  println(h(3, 4))
  println(5.f)
  println(k("a"))
  println("b".k)
  val m = g
  println(m())
  println([1, 2].map(f).show)
"#,
        "2\ng\n3\n12\n6\na!\nb!\ng\n3\n[2,3]\n",
    );
    assert_prints(
        r#"import std/core/vector
val empty = 7
fun main()
  val v : vector<int> = empty()
  println(v.length + empty)
"#,
        "7\n",
    );
    assert_error(
        r#"val f = fn(x : int) x + 1
fun main()
  println(f("a"))
"#,
        "3:13: type mismatch: expected `int`, found `string`",
    );
}

/// Named arguments are computed as they are written, not in the order of the parameters.
#[test]
fn adr0309_i1_named_arguments_are_computed_as_written() {
    assert_prints(
        r#"fun nz(n : int)
  println(n); n
fun f(a : int, b : int, c : int = 5) a * 100 + b * 10 + c
struct pt
  x : int
  y : int
fun main()
  println(f(b = nz(1), a = nz(2)))
  println(f(nz(3), c = nz(1), b = nz(2)))
  val p = Pt(y = nz(4), x = nz(5))
  println(p.x)
  val g = fn(k : int, m : int) k - m
  println(g(m = nz(6), k = nz(7)))
  println(p(y = nz(8), x = nz(9)).y)
"#,
        "1\n2\n215\n3\n1\n2\n321\n4\n5\n5\n6\n7\n1\n8\n9\n8\n",
    );
}
