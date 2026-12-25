//! ADR 0328: finalizers run when an operation does not resume.
//!
//! The expected outputs are those of Koka 3.2.9.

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

fn assert_prints(source: &str, expected: &str) {
    let mods = compile(source).expect("compile");
    assert_e2e_without_and_with_optimization(&mods, expected);
}

fn assert_error(source: &str, error: &str) {
    assert_eq!(compile(source).expect_err("error"), error);
}

#[test]
fn adr0328_i1_handler_values_and_handle() {
    assert_prints(
        r#"effect ask
  ctl ask() : int
effect cnt
  fun tick() : int
val seven = handler { ctl ask() resume(7) }
fun run-with(h : (() -> <ask|e> int) -> e int) : e int
  h { ask() + ask() }
fun mk(n : int)
  val h = handler
    ctl ask() resume(n)
    return(x : int) { show(x) ++ "!" }
  h
fun main()
  println(seven { ask() + 1 })
  println(run-with(seven))
  val three = handler { ctl ask() resume(3) }
  println(run-with(three))
  println(handle(fn() { ask() * 2 }) { ctl ask() resume(4) })
  println(mk(5)(fn() ask() + 1))
  val f = fn() { println("action"); 10 }
  println(handle(f) { return(x) x + 1 })
  println(handle(fn() { tick() + tick() }) { fun tick() 21 })
"#,
        "8\n14\n6\n8\n6!\naction\n11\n42\n",
    );
}

#[test]
fn adr0328_i2_clauses_run_in_order() {
    assert_prints(
        r#"effect eff
  val lim : int
  ctl op(x : int) : int
fun full(body : () -> <console,exn,eff> int, where : string) : <console,exn> string
  with handler
    initially(i)
      println("init " ++ show(i))
      if where == "init" then throw("init")
    val lim =
      println("val")
      if where == "val" then throw("val")
      10
    ctl op(x) resume(x + 1)
    return(r : int)
      println("return")
      if where == "return" then throw("return")
      show(r)
    finally
      println("fin")
  println("body")
  body()
fun t(where : string, body)
  println(try(fn(ex) "caught " ++ ex.message, { full(body, where) }))
fun main()
  t("", { op(1) })
  t("", { lim + lim })
  t("init", { 1 })
  t("val", { 1 })
  t("return", { 1 })
  t("body", { throw("body") })
"#,
        "init 0\nval\nbody\nreturn\nfin\n2\ninit 0\nval\nbody\nreturn\nfin\n20\ninit 0\ncaught init\ninit 0\nval\nfin\ncaught val\ninit 0\nval\nbody\nreturn\nfin\ncaught return\ninit 0\nval\nbody\nfin\ncaught body\n",
    );
    assert_error(
        r#"effect ch
  ctl pick(n : int) : int
fun main()
  val r = handle(fn() { pick(1) })
    ctl pick(k) resume(k)
    finally println("a")
    finally println("b")
  println(r)
"#,
        "main.kk:7:5: a handler has more than one `finally` clause",
    );
}

#[test]
fn adr0328_i3_i4_finalizers_run_once() {
    assert_prints(
        r#"effect ex
  final ctl stop(s : string) : a
effect ch
  ctl pick(n : int) : int
fun fins(n : int, act : () -> <pure,console|e> int) : <pure,console|e> int
  if n <= 0 then act() else
    finally({ println("fin " ++ show(n)) }, { fins(n - 1, act) })
fun f1(n)
  with final ctl stop(s) { println("clause " ++ s); 1 }
  val r = fins(n, { stop("a") })
  println("not here")
  r
fun f2(n)
  with ctl pick(k) { println("clause " ++ show(k)); k }
  val r = fins(n, { pick(n) })
  println("not here")
  r
fun f3(b : bool)
  with ctl pick(k) { if b then resume(k + 1) else { println("no"); 0 } }
  fins(1, { val r = pick(5); println("resumed"); r })
fun f4(b : bool)
  with ctl pick(k)
    if b then throw("before")
    val r : int = resume(k)
    println("after " ++ show(r))
    throw("after")
  fins(2, { pick(5) })
fun f5()
  with ctl pick(k) { throw("tail") }
  fins(2, { pick(5) })
fun f6()
  with final ctl stop(s) { println("clause not run"); 1 }
  finally({ println("outer fin") }, { finally({ throw("bad fin") }, { stop("a") }) })
fun f7()
  with raw ctl pick(k) { println("raw"); k }
  fins(2, { pick(5) })
fun t(name : string, a)
  println("-- " ++ name)
  println(try(fn(ex) { println("caught " ++ ex.message); -1 }, a))
fun main()
  t("f1 0", { f1(0) })
  t("f1 1", { f1(1) })
  t("f1 2", { f1(2) })
  t("f2 0", { f2(0) })
  t("f2 1", { f2(1) })
  t("f2 2", { f2(2) })
  t("f3 t", { f3(True) })
  t("f3 f", { f3(False) })
  t("f4 t", { f4(True) })
  t("f4 f", { f4(False) })
  t("f5", f5)
  t("f6", f6)
  t("f7", f7)
"#,
        "-- f1 0\nclause a\n1\n-- f1 1\nfin 1\nclause a\n1\n-- f1 2\nfin 1\nfin 2\nclause a\n1\n-- f2 0\nclause 0\n0\n-- f2 1\nclause 1\nfin 1\n1\n-- f2 2\nclause 2\nfin 1\nfin 2\n2\n-- f3 t\nresumed\nfin 1\n6\n-- f3 f\nno\nfin 1\n0\n-- f4 t\nfin 1\nfin 2\ncaught before\n-1\n-- f4 f\nfin 1\nfin 2\nafter 5\ncaught after\n-1\n-- f5\nfin 1\nfin 2\ncaught tail\n-1\n-- f6\nouter fin\ncaught bad fin\n-1\n-- f7\nraw\n5\n",
    );
    assert_prints(
        r#"effect ch
  ctl pick(n : int) : int
fun full(act)
  with handler
    ctl pick(k)
      if k == 0 then return 100
      val a : int = if k > 5 then resume(k) else 7
      match a
        8 -> return a
        _ -> ()
      val b = a * 2
      b + 1
    return(x : int) x + 1000
  finally({ println("fin") }, act)
fun main()
  println(full({ pick(0) }))
  println(full({ pick(6) }))
  println(full({ pick(3) }))
  println(full({ pick(6) + pick(3) }))
  println(full({ pick(6) + pick(0) }))
"#,
        "fin\n100\nfin\n2013\nfin\n15\nfin\n31\nfin\n201\n",
    );
    assert_prints(
        r#"effect ch
  ctl pick(n : int) : int
fun full(act)
  with ctl pick(k)
    val a : int = if k > 5 then return resume(k) else 7
    if k == 3 then { val r : int = resume(a); r * 2 } else a + 1
  finally({ println("fin") }, act)
fun main()
  println(full({ pick(6) }))
  println(full({ pick(3) }))
  println(full({ pick(1) }))
  println(full({ pick(6) + pick(3) }))
"#,
        "fin\n6\nfin\n14\nfin\n8\nfin\n26\n",
    );
    assert_error(
        r#"effect ch
  ctl pick(n : int) : int
fun main()
  with ctl pick(k)
    val f = fn() resume(k)
    f()
  println(pick(5))
"#,
        "main.kk:5:18: `resume` inside a function value is not supported",
    );
    assert_error(
        r#"effect ch
  ctl pick(n : int) : int
fun main()
  with ctl pick(k) { val a : () = resume(1); if k > 100 then resume(2) else a }
  println(pick(5))
"#,
        "main.kk:4:8: a clause with a `resume` after another `resume` is not supported",
    );
    assert_error(
        r#"effect ch
  fun pick(n : int) : int
fun main()
  val r = handle(fn() { pick(1) }) { ctl pick(k) resume(k + 4) }
  println(r)
  val s = handle(fn() { pick(1) }) { ctl pick(k) k }
  println(s)
"#,
        "main.kk:6:38: the operation `pick` is not declared as `ctl`, and its clause does not always end with `resume`",
    );
}

#[test]
fn adr0328_i5_an_exit_returns_to_the_innermost_resume() {
    assert_prints(
        r#"effect flip
  ctl flip() : bool
effect stop
  ctl stop(x : int) : int
fun nest(n : int) : <console,div,stop> int
  if n > 2 then stop(n) else
    val r = 
      with ctl stop(x) { println("at " ++ show(n)); x }
      finally({ println("fin " ++ show(n)) }, { nest(n + 1) })
    if n == 0 then r else stop(r)
effect both
  ctl go() : int
  final ctl quit(x : int) : a
fun main()
  val r =
    with handler
      ctl go()
        println("go")
        val x : int = resume(1)
        println("resumed " ++ show(x))
        x + 1
      final ctl quit(x) { println("quit"); x * 10 }
      return(x) x + 1000
    finally({ println("fin outer") })
      val y = go()
      finally({ println("fin inner") }, { quit(4 + y) })
  println(r)
  with final ctl stop(x) { println("out") }
  println(nest(0))
"#,
        "go\nfin inner\nfin outer\nquit\nresumed 50\n51\nat 2\nfin 2\nat 1\nfin 1\nat 0\nfin 0\n3\n",
    );
    assert_prints(
        r#"effect ch
  ctl pick(n : int) : int
effect out
  final ctl leave(n : int) : a
fun main()
  val r = 
    with final ctl leave(n) { println("leave"); n }
    finally({ println("fin out") })
      with ctl pick(k) { if k == 0 then leave(9) else resume(k) }
      finally({ println("fin in") }, { pick(1) + pick(0) })
  println(r)
"#,
        "fin in\nfin out\nleave\n9\n",
    );
}

#[test]
fn adr0328_i6_try_does_not_catch_an_exit() {
    assert_prints(
        r#"effect stop
  final ctl stop(x : int) : a
effect sel
  ctl sel(x : int) : int
fun main()
  val r =
    with final ctl stop(x) { println("stop"); x }
    try(fn(ex) { println("try " ++ ex.message); 0 })
      finally({ println("fin") }, { stop(3) })
  println(r)
  val q =
    with ctl sel(x) x
    try(fn(ex) { println("try " ++ ex.message); 0 }) { sel(4) + 1 }
  println(q)
"#,
        "fin\nstop\n3\n4\n",
    );
}

#[test]
fn adr0328_a1_operations_in_recursive_functions() {
    assert_prints(
        r#"effect ask
  final ctl leave(n : int) : a
fun go(n : int) : <div,ask> int
  if n == 0 then leave(7) else 1 + go(n - 1)
fun one(k : int) : div int
  with final ctl leave(n) n + k
  go(10)
fun main()
  println("a")
  println(one(2))
  println("b")
"#,
        "a\n9\nb\n",
    );
    assert_prints(
        r#"effect amb
  ctl flip() : bool
effect cut
  final ctl cut(s : string) : a
effect log
  fun log(s : string) : ()
fun fin(s : string, act : () -> <console,div,exn|e> a) : <console,div,exn|e> a
  finally({ println("~" ++ s) }, act)
fun deep(n : int) : <console,div,exn,amb,cut,log> int
  if n == 0 then { if flip() then 1 else cut("zero") }
  else fin(show(n)) { log("in " ++ show(n)); val r = deep(n - 1); log("out " ++ show(n)); r + (if flip() then 10 else 0) }
fun handle-all(flips : list<bool>, n : int)
  var left := flips
  var count := 0
  val r = 
    with fun log(s) { count := count + 1; println("log " ++ s) }
    with handler
      return(x : int) Just(x)
      final ctl cut(s) { println("cut " ++ s); Nothing }
    with handler
      ctl flip()
        match left
          Cons(b, rest) -> { left := rest; val z : int = resume(b); println("back " ++ show(z)); z * 2 }
          Nil -> { println("none"); 0 - 5 }
      finally { println("amb done") }
    deep(n)
  println(r.show ++ " " ++ count.show)
fun main()
  handle-all([True, True, False], 2)
  handle-all([False], 2)
  handle-all([True, True], 2)
  handle-all([], 1)
"#,
        "log in 2\nlog in 1\nlog out 1\n~1\nlog out 2\n~2\nback 11\nback 22\nback 44\namb done\nJust(88) 4\nlog in 2\nlog in 1\n~1\n~2\namb done\ncut zero\nNothing 2\nlog in 2\nlog in 1\nlog out 1\n~1\nlog out 2\nnone\n~2\nback -5\nback -10\namb done\nJust(-20) 4\nlog in 1\nnone\n~1\namb done\nJust(-5) 1\n",
    );
    assert_prints(
        r#"effect yield
  ctl yield(x : int) : bool
effect stop
  final ctl stop() : a
fun iter(xs : list<int>) : <yield,console> ()
  match xs
    Nil -> ()
    Cons(x, xx) -> if yield(x) then iter(xx) else println("stopped")
fun first-big(xs : list<int>, lim : int) : console maybe<int>
  with handler
    return(_) Nothing
    ctl yield(x) if x > lim then Just(x) else resume(True)
  finally({ println("closed") }, { iter(xs) })
fun sum-all(xs : list<int>) : console int
  var s := 0
  with ctl yield(x) { s := s + x; resume(x != 4) }
  iter(xs)
  s
fun collect(xs : list<int>) : console list<int>
  with handler
    return(_) []
    ctl yield(x) Cons(x, resume(True))
  iter(xs)
fun outer(xs : list<int>) : console string
  with handler
    return(s : string) s ++ "."
    final ctl stop() "stopped early"
  val r = 
    with handler
      return(_) 0
      ctl yield(x) if x == 3 then stop() else 1 + resume(True)
    finally({ println("iter closed") }, { iter(xs) })
  show(r)
fun main()
  println(first-big([1,5,9], 4).show)
  println(first-big([1,5,9], 10).show)
  println(sum-all([1,2,4,8]))
  println(collect([1,2,3]).show)
  println(outer([1,2]))
  println(outer([1,2,3,4]))
"#,
        "closed\nJust(5)\nclosed\nNothing\nstopped\n7\n[1,2,3]\niter closed\n2.\niter closed\nstopped early\n",
    );
    assert_prints(
        r#"effect effa
  ctl a1(x : int) : int
effect effb
  ctl a2(x : int) : int
fun body() : <effa,effb,console> int
  val p = a1(1)
  val q = a2(p)
  finally({ println("f " ++ show(q)) }, { a1(q) + a2(p) })
fun main()
  val r = 
    with ctl a1(x) { val r : int = resume(x + 1); println("a1 " ++ show(x)); r + 1 }
    with ctl a2(x) { if x > 2 then a1(x) else { val r : int = resume(x + 10); r * 2 } }
    body()
  println(r)
  val t = 
    with ctl a2(x) { if x > 2 then x else { val r : int = resume(x + 10); r * 2 } }
    with ctl a1(x) { if x > 5 then a2(x) else resume(x + 1) }
    body()
  println(t)
  val u = 
    with ctl a1(x) resume(x * 2)
    with ctl a2(x) { val y = a1(x); val z : int = resume(y); a1(z) }
    body()
  println(u)
"#,
        "f 12\na1 12\na1 1\n102\nf 12\n24\nf 4\n48\n",
    );
    assert_prints(
        r#"effect ex2
  final ctl raise2(s : string) : a
fun tr(act : () -> <ex2|e> a, h : string -> e a) : e a
  with final ctl raise2(s) h(s)
  act()
fun main()
  println(tr({ tr({ raise2("in") }, fn(s) raise2(s ++ "+")) }, fn(s) s ++ "!"))
  println(try(fn(e) e.message, { tr({ throw("exn") }, fn(s) s) }))
  println(tr({ try(fn(e) "no", { raise2("pass") }) }, fn(s) s))
  println(tr({ finally({ println("x") }, { tr({ raise2("deep") }, fn(s) { println("h"); raise2(s ++ "2") }) }) }, fn(s) s))
  println(try(fn(e) "c:" ++ e.message, { tr({ finally({ throw("fin") }, { raise2("a") }) }, fn(s) s) }))
  val l = [1, 2, 3].map(fn(i) tr({ if i == 2 then raise2("two") else show(i) }, fn(s) s))
  println(l.join(","))
"#,
        "in+!\nexn\npass\nh\nx\ndeep2\nc:fin\n1,two,3\n",
    );
    assert_prints(
        r#"effect ctx
  val depth : int
  ctl fail(s : string) : int
fun nest(n : int) : <div,console,ctx> int
  if n == 0 then fail("d" ++ show(depth)) + 1
  else
    val d = depth
    with handler
      initially(_) println("enter " ++ show(d))
      val depth = d + 1
      ctl fail(s) if d == 1 then { println("skip " ++ s); 100 } else fail(s ++ "<")
      return(x) x + 1
      finally println("leave " ++ show(d))
    nest(n - 1)
fun main()
  val r =
    with handler
      val depth = 0
      ctl fail(s) { println("top " ++ s); resume(7) }
    nest(1) + nest(3)
  println(r)
"#,
        "enter 0\ntop d1<\nleave 0\nenter 0\nenter 1\nenter 2\nskip d3<\nleave 2\nleave 1\nleave 0\n108\n",
    );
}

/// ADR 0307: a clause of the standard library without a lowering stops where it runs.
#[test]
fn adr0328_a3_a_library_with_two_resumes_stops_where_it_runs() {
    let mods = compile(
        r#"import std/text/parse
fun main()
  println("a")
  match "1".slice.parse({ choose([{ char('a') }, { char('b') }]) })
    ParseOk(x, _) -> println(x)
    ParseError(m, _) -> println(m)
"#,
    )
    .expect("compile");
    assert_e2e_stops_after(
        &mods,
        "a\nstd/text/parse.kk:82:5: a clause with a `resume` after another `resume` is not supported\n",
    );
}
