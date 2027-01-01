//! ADR 0463: explicit `rcontext.finalize(r)` for ordinary Koka `raw ctl` captured continuations.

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
fn adr0463_i1_a1_types_and_selects_raw_context_actions() {
    // Positive: operation result `()`, handler result `int`.
    assert_prints(
        r#"effect pause
  ctl pause() : ()
fun run-direct(do-resume : bool) : <console> int
  with raw ctl pause()
    if do-resume
    then rcontext.resume(())
    else rcontext.finalize(42)
  pause()
  println("after")
  10
type deferred
  DVal(v : int)
  DFn(f : () -> <console> deferred)
fun run-deferred(do-resume : bool) : <console> int
  val action =
    with raw ctl pause()
      if do-resume
      then DFn(fn() rcontext.resume(()))
      else DFn(fn() rcontext.finalize(DVal(42)))
    pause()
    println("after-def")
    DVal(10)
  match action
    DVal(v) -> v
    DFn(f) -> match f()
      DVal(v) -> v
      DFn(_) -> -1
fun main()
  println(run-direct(True))
  println(run-direct(False))
  println(run-deferred(True))
  println(run-deferred(False))
"#,
        "after\n10\n42\nafter-def\n10\n42\n",
    );

    // Negative: swapped argument types for `rcontext.resume` and `rcontext.finalize`.
    let bad_resume = compile(
        r#"effect pause
  ctl pause() : ()
fun run() : int
  with raw ctl pause()
    rcontext.resume(42)
  pause()
  10
fun main()
  println(run())
"#,
    );
    assert!(
        bad_resume.is_err(),
        "expected type error for rcontext.resume(42) when op returns ()"
    );

    let bad_finalize = compile(
        r#"effect pause
  ctl pause() : ()
fun run() : int
  with raw ctl pause()
    rcontext.finalize(())
  pause()
  10
fun main()
  println(run())
"#,
    );
    assert!(
        bad_finalize.is_err(),
        "expected type error for rcontext.finalize(()) when handler returns int"
    );

    // User-defined `resume` and `finalize` methods on ordinary values still resolve normally.
    assert_prints(
        r#"fun resume(x : int, y : int) : int
  x + y
fun finalize(x : int, y : int) : int
  x * y
fun run-shadowed() : int
  with raw ctl pause()
    val rcontext = 6
    rcontext.resume(1) + rcontext.finalize(7)
  pause()
  0
effect pause
  ctl pause() : ()
fun main()
  val n = 10
  println(n.resume(2))
  println(n.finalize(3))
  println(run-shadowed())
"#,
        "12\n30\n49\n",
    );
}

#[test]
fn adr0463_i2_i3_a2_finalizes_parked_frames_in_order() {
    // Nested `finally` blocks run inner-to-outer on finalize without running post-op code,
    // and returning closures does not run anything until called.
    assert_prints(
        r#"effect pause
  ctl pause() : ()
type state
  Done(v : int)
  Parked(res : () -> <console,exn> state, fin : () -> <console,exn> state)
fun park(action : () -> <pause,console,exn> int) : <console,exn> state
  with raw ctl pause()
    Parked(fn() rcontext.resume(()), fn() rcontext.finalize(Done(99)))
  val x = action()
  println("post-op")
  Done(x)
fun main()
  val p = park fn()
    finally(fn() println("outer-fin"))
      finally(fn() println("inner-fin"))
        pause()
        println("after-pause")
        7
  println("created")
  val r = match p
    Done(v) -> v
    Parked(_, fin) -> match fin()
      Done(v) -> v
      Parked(_, _) -> -1
  println(r)
  // Second call on consumed capture throws without re-running finalizers.
  val second = try(fn(e) { println("consumed"); -2 })
    match p
      Done(v) -> v
      Parked(res, _) -> match res()
        Done(v) -> v
        Parked(_, _) -> -1
  println(second)
"#,
        "created\ninner-fin\nouter-fin\n99\nconsumed\n-2\n",
    );

    // Resuming first prevents later `finalize` from running finalizers.
    assert_prints(
        r#"effect pause
  ctl pause() : ()
type state
  Done(v : int)
  Parked(res : () -> <console,exn> state, fin : () -> <console,exn> state)
fun park(action : () -> <pause,console,exn> int) : <console,exn> state
  with raw ctl pause()
    Parked(fn() rcontext.resume(()), fn() rcontext.finalize(Done(99)))
  Done(action())
fun main()
  val p = park fn()
    finally(fn() println("fin"))
      pause()
      println("resumed")
      11
  val r1 = match p
    Done(v) -> v
    Parked(res, _) -> match res()
      Done(v) -> v
      Parked(_, _) -> -1
  println(r1)
  val r2 = try(fn(e) { println("consumed"); -2 })
    match p
      Done(v) -> v
      Parked(_, fin) -> match fin()
        Done(v) -> v
        Parked(_, _) -> -1
  println(r2)
"#,
        "resumed\nfin\n11\nconsumed\n-2\n",
    );

    // Finalizer throwing an exception propagates after running outer finalizer.
    assert_prints(
        r#"effect pause
  ctl pause() : ()
type state
  Done(v : int)
  Parked(res : () -> <console,exn> state, fin : () -> <console,exn> state)
fun park(action : () -> <pause,console,exn> int) : <console,exn> state
  with raw ctl pause()
    Parked(fn() rcontext.resume(()), fn() rcontext.finalize(Done(99)))
  Done(action())
fun main()
  val p = park fn()
    finally(fn() println("outer-fin"))
      finally(fn() throw("boom"))
        pause()
        println("never")
        7
  val r = try(fn(e) { println("caught " ++ e.message); -1 })
    match p
      Done(v) -> v
      Parked(_, fin) -> match fin()
        Done(v) -> v
        Parked(_, _) -> -2
  println(r)
"#,
        "outer-fin\ncaught boom\n-1\n",
    );

    // Resuming under a different outer `ask` handler sees the caller's handler.
    assert_prints(
        r#"effect pause
  ctl pause() : ()
effect ask
  fun ask() : int
type state<e>
  Done(v : int)
  Parked(res : () -> e state<e>, fin : () -> e state<e>)
fun with-ask(value : int, action : () -> <ask|e> a) : e a
  with fun ask() value
  action()
fun park(action : () -> <pause|e> int) : e state<e>
  with raw ctl pause()
    Parked(fn() rcontext.resume(()), fn() rcontext.finalize(Done(99)))
  Done(action())
fun step(s : state<e>) : e state<e>
  match s
    Done(v) -> Done(v)
    Parked(res, _) -> res()
fun cancel(s : state<e>) : e state<e>
  match s
    Done(v) -> Done(v)
    Parked(_, fin) -> fin()
fun val-of(s : state<e>) : int
  match s
    Done(v) -> v
    Parked(_, _) -> -1
fun main()
  val p1 = with-ask(7, fn() park(fn() { pause(); ask() + 1 }))
  val r1 = with-ask(42, fn() p1.step)
  val p2 = with-ask(7, fn() park(fn() { finally(fn() println("ask=" ++ show(ask())), fn() { pause(); ask() }) }))
  val r2 = with-ask(100, fn() p2.cancel)
  println(val-of(r1))
  println(val-of(r2))
"#,
        "ask=100\n43\n99\n",
    );

    // Calling `finalize` under another same-named `pause` handler targets the capturing marker.
    assert_prints(
        r#"effect pause
  ctl pause() : ()
type state
  Done(v : int)
  Parked(res : () -> <console,exn> state, fin : () -> <console,exn> state)
fun park(action : () -> <pause,console,exn> int) : <console,exn> state
  with raw ctl pause()
    Parked(fn() rcontext.resume(()), fn() rcontext.finalize(Done(11)))
  Done(action())
fun main()
  val p = park fn()
    finally(fn() println("inner-target"))
      pause()
      0
  val r =
    with raw ctl pause()
      println("wrong-handler")
      rcontext.finalize(22)
    match p
      Done(v) -> v
      Parked(_, fin) -> match fin()
        Done(v) -> v
        Parked(_, _) -> -1
  println(r)
"#,
        "inner-target\n11\n",
    );
}

#[test]
fn adr0463_i4_a2_preserves_other_handler_paths() {
    assert_prints(
        r#"effect ch
  ctl pick(n : int) : int
effect ask
  fun ask() : int
effect ex
  final ctl stop(n : int) : a
fun main()
  val a =
    with ctl pick(n)
      if n > 0 then resume(n + 1) else 0
    finally(fn() println("fin-ctl"))
      pick(4)
  val b =
    with raw ctl pick(n)
      println("legacy-raw")
      n
    finally(fn() println("fin-legacy"))
      pick(5)
  val c =
    with fun ask() 7
    ask() * 6
  val d =
    with final ctl stop(n)
      n + 1
    finally(fn() println("fin-stop"))
      stop(8)
  println(a)
  println(b)
  println(c)
  println(d)
"#,
        "fin-ctl\nlegacy-raw\nfin-stop\n5\n5\n42\n9\n",
    );
}

#[test]
fn tail_rcontext_resume_under_outer_effect_runs_linearly_and_unwinds_finally() {
    assert_prints(
        r#"effect outer
  fun bump(x : int) : int
effect inner
  ctl read() : int
effect abort-op
  final ctl abort(v : int) : a
fun churn(n : int, acc : int) : <outer,inner,div> int
  if n <= 0 then acc else
    val a = bump(n)
    val b = read()
    churn(n - 1, acc + a + b)
fun main()
  val total =
    with fun bump(x) x
    with raw ctl read()
      rcontext.resume(1)
    finally(fn() println("fin-ok"))
      churn(5000, 0)
  println(total)

  val stopped =
    with fun bump(x) x
    with final ctl abort(v) v
    with raw ctl read()
      rcontext.resume(1)
    finally(fn() println("fin-abort"))
      val _ = bump(1)
      val _ = read()
      abort(77)
  println(stopped)
"#,
        "fin-ok\n12507500\nfin-abort\n77\n",
    );
}
