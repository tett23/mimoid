//! ADR 0310: `return` ends the function around it.
//!
//! The expected output is that of Koka 3.2.9, but for a `return` in an argument, for which
//! Koka 3.2.9 stops with an internal error.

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

#[test]
fn adr0310_i1_a_return_skips_the_rest_of_the_function() {
    assert_prints(
        r#"import std/num/float64

fun first(x : int) : int
  if x > 3 then return 100
  x + 1

fun nested(m : maybe<int>) : int
  match m
    Just(v) ->
      if v > 3 then return v
    Nothing -> return 0
  -1

fun bound(m : maybe<int>) : int
  val v = match m
    Nothing -> return 7
    Just(x) -> x
  v * 2

fun branch(x : int) : int
  val r = if x > 3 then (return 1) else 2
  r + 1

fun no-then(x : int) : int
  if x > 3 return 100
  x + 1

fun both(x : int) : int
  if x > 3 then return 1 else return 2

fun pair(p : (int, maybe<int>)) : int
  if p.fst > 3 then return p.fst
  val (a, b) = p
  match b
    Just(n) | n > 5 -> return n
            | n > 4 -> a
    _ -> 0

fun float(x : float64) : float64
  val r = if x > 3.0 then (return 0.5) else 2.0
  if r == 2.0 then x + 1.0 else 0.0

fun main()
  println(first(5))
  println(first(1))
  println(nested(Just(9)))
  println(nested(Just(1)))
  println(nested(Nothing))
  println(bound(Nothing))
  println(bound(Just(4)))
  println(branch(5))
  println(branch(1))
  println(no-then(5))
  println(no-then(1))
  println(both(5))
  println(both(1))
  println(pair((9, Nothing)))
  println(pair((1, Just(8))))
  println(pair((1, Just(5))))
  println(pair((1, Just(1))))
  println(float(5.0).show)
  println(float(1.5).show)
"#,
        "100\n2\n9\n-1\n0\n7\n8\n1\n3\n100\n2\n1\n2\n9\n8\n1\n0\n0.5\n2.5\n",
    );
}

#[test]
fn adr0310_i2_the_computations_before_a_return_run_once() {
    assert_prints(
        r#"fun say(s : string, x : int) : console int
  println(s)
  x

fun f(x : int) : console int
  println("start")
  val a = say("a", x)
  if a > 3 then
    println("early")
    return say("result", 100)
  println("late")
  a + 1

fun main()
  println(f(5))
  println(f(1))
"#,
        "start\na\nearly\nresult\n100\nstart\na\nlate\n2\n",
    );
}

#[test]
fn adr0310_i3_a_return_ends_only_the_innermost_function() {
    assert_prints(
        r#"effect ask
  fun ask() : int

effect halt
  ctl stop(n : int) : int

fun loop() : <console,div> int
  var i := 0
  while { i < 4 }
    i := i + 1
    if i == 2 then return ()
    println(i)
  i * 10

fun until(n : int) : div int
  var i := 0
  while { if i >= n then return False; True }
    i := i + 1
  i

fun rest(x : int) : int
  with fun ask() 7
  if x > 3 then return ask()
  ask() + 1

fun after(x : int) : int
  val r =
    with fun ask() 7
    if x > 3 then return ask()
    ask() + 1
  r * 100

fun clause(x : int) : int
  with ctl stop(n)
    if n > 3 then return n
    resume(n + 1)
  stop(x) + 100

fun local(x : int) : int
  fun g(y : int) : int
    if y > 3 then return 50
    y + 1
  g(x) + g(1)

fun main()
  println([1,2].map(fn(x) { if x > 1 then return 50; x }).show)
  println([1,2].map fn(x)
    if x > 1 then return 50
    x
  )
  [1,2,3].foreach fn(x)
    if x == 2 then return ()
    println(x)
  println(loop())
  println(until(3))
  println(rest(5))
  println(rest(1))
  println(after(5))
  println(after(1))
  println(clause(5))
  println(clause(1))
  println(local(5))
"#,
        "[1,50]\n[1,50]\n1\n3\n1\n3\n4\n40\n3\n7\n8\n700\n800\n5\n102\n52\n",
    );
}

/// The language defines the result: Koka 3.2.9 stops with an internal error.
#[test]
fn adr0310_i1_a_return_in_an_argument_ends_the_function() {
    assert_prints(
        r#"fun f(x : int) : int
  x + (if x > 0 then return 5 else 2)

fun g(p : (int, int)) : int
  val (a, b) = if p.fst > 3 then return 9 else p
  a + b

fun h(x : int) : int
  [x, if x > 0 then return 7 else 1].sum

fun main()
  println(f(1))
  println(f(0))
  println(g((4, 1)))
  println(g((1, 1)))
  println(h(1))
  println(h(0))
"#,
        "5\n2\n9\n2\n7\n1\n",
    );
}

#[test]
fn adr0310_i5_a_return_outside_a_function_is_an_error() {
    let source = "val x : int = if True then (return 1) else 2\n\nfun main()\n  println(x)\n";
    assert_eq!(
        compile(source).expect_err("a return outside a function"),
        "main.kk:1:29: unsupported return in this position"
    );
}

#[test]
fn adr0310_a3_a_returned_call_stays_a_tail_call() {
    assert_prints(
        r#"fun count(n : int, acc : int) : div int
  if n == 0 then return acc
  return count(n - 1, acc + 1)

fun main()
  println(count(1000000, 0))
"#,
        "1000000\n",
    );
}
