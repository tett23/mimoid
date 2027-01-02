//! ADR 0408: allow sequential Koka resumption in ordinary `ctl` clauses.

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
fn adr0408_i1_i2_resumes_in_order_and_uses_the_clause_result() {
    assert_prints(
        r#"effect pick
  ctl choose(label : string) : int

effect outer
  fun bias() : int

fun run-choice(action : () -> <pick,outer,console> int) : <outer,console> int
  with handler
    return(x)
      println("ret:" ++ x.show)
      x + 100
    ctl choose(label)
      println("enter:" ++ label)
      val r1 = resume(1)
      if r1 >= 110 then
        println("first-ok:" ++ r1.show)
        r1
      else
        println("retry:" ++ r1.show)
        val r2 = resume(2)
        if r2 >= 110 then
          println("second-ok:" ++ r2.show)
          r2
        else
          println("both-fail:" ++ r1.show ++ "," ++ r2.show)
          r1 - 1000

  action()

fun main()
  with fun bias() 10
  // Initial success: second resume must not run (I1, I2).
  val ok1 = run-choice fn()
    val x = choose("one")
    println("body:" ++ x.show)
    x + bias()
  println("res1=" ++ ok1.show)

  // Initial failure, second retry succeeds (I1, I2).
  val ok2 = run-choice fn()
    val x = choose("two")
    println("body:" ++ x.show)
    if x == 1 then 1 else x + bias()
  println("res2=" ++ ok2.show)

  // Both fail: clause returns its chosen result based on first failure (I1).
  val fail = run-choice fn()
    val x = choose("three")
    println("body:" ++ x.show)
    x + 1
  println("res3=" ++ fail.show)
"#,
        concat!(
            "enter:one\n",
            "body:1\n",
            "ret:11\n",
            "first-ok:111\n",
            "res1=111\n",
            "enter:two\n",
            "body:1\n",
            "ret:1\n",
            "retry:101\n",
            "body:2\n",
            "ret:12\n",
            "second-ok:112\n",
            "res2=112\n",
            "enter:three\n",
            "body:1\n",
            "ret:2\n",
            "retry:102\n",
            "body:2\n",
            "ret:3\n",
            "both-fail:102,103\n",
            "res3=-898\n",
        ),
    );

    // Outer and inner `finally` frames with a non-resuming branch and sequential resumption.
    assert_prints(
        r#"effect ch
  ctl pick(n : int) : int

fun run-fin(k : int) : console int
  with handler
    finally
      println("outer-fin")
    ctl pick(n)
      if n == 0 then 99
      else
        val a = resume(n)
        if a > 10 then a else resume(n + 10)
  finally({ println("inner-fin") })
    pick(k) + 5

fun main()
  println(run-fin(0))
  println("---")
  println(run-fin(8))
  println("---")
  println(run-fin(1))
"#,
        "inner-fin\nouter-fin\n99\n---\ninner-fin\nouter-fin\n13\n---\ninner-fin\ninner-fin\nouter-fin\n16\n",
    );
}

#[test]
fn adr0408_i3_i4_preserves_shared_cells_and_checks_escape() {
    assert_prints(
        r#"effect probe
  ctl try-both(restore : bool) : int

fun run-cell(restore : bool) : <console,exn> int
  var cell := 10
  with ctl try-both(do-restore)
    val saved = cell
    val r1 = resume(1)
    if r1 > 0 then r1
    else
      if do-restore then cell := saved
      resume(2)
  val choice = try-both(restore)
  val before = cell
  cell := before + choice
  if choice == 1 then -1 else cell

fun main()
  println("restored=" ++ run-cell(True).show)
  println("unrestored=" ++ run-cell(False).show)
"#,
        "restored=12\nunrestored=13\n",
    );

    // I4: escaping resume inside a non-tail function value stays rejected.
    let err_non_tail = compile(
        r#"effect ch
  ctl pick(n : int) : int
fun main()
  with ctl pick(k)
    val f = fn() resume(k)
    f()
  println(pick(5))
"#,
    )
    .expect_err("expected escaping resume in non-tail closure to be rejected");
    assert!(
        err_non_tail.contains("`resume` inside a function value is not supported"),
        "unexpected error: {err_non_tail}"
    );

    // I4: escaping resume with a `finally` clause on the handler stays rejected.
    let err_finally_escape = compile(
        r#"effect gen
  ctl yield(x : int) : ()
type stream<e>
  Done
  More(value : int, next : () -> e stream<e>)
fun main()
  val s =
    with handler
      finally
        println("fin")
      return(_) Done
      ctl yield(x)
        More(x, fn() resume(()))
    yield(1)
  match s
    Done -> ()
    More(v, _) -> println(v)
"#,
    )
    .expect_err("expected escaping resume with finally clause to be rejected");
    assert!(
        err_finally_escape.contains("`resume` inside a function value is not supported"),
        "unexpected error: {err_finally_escape}"
    );
}
