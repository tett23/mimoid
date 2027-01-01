//! ADR 0464: shallow resumption `rcontext.resume-shallow(x)` for ordinary Koka `raw ctl`.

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
fn adr0464_i1_i2_resume_shallow_skips_reinstall_while_resume_reinstalls() {
    assert_prints(
        r#"effect yield-op
  ctl step(n : int) : int
fun run-deep() : <console> int
  with raw ctl step(n)
    println("inner " ++ show(n))
    rcontext.resume(n + 10)
  val a = step(1)
  val b = step(2)
  a + b
fun run-shallow() : <console> int
  with fun step(n)
    println("outer " ++ show(n))
    n + 100
  with raw ctl step(n)
    println("inner " ++ show(n))
    rcontext.resume-shallow(n + 10)
  val a = step(1)
  val b = step(2)
  a + b
fun main()
  println(run-deep())
  println(run-shallow())
"#,
        "inner 1\ninner 2\n23\ninner 1\nouter 2\n113\n",
    );
}

#[test]
fn adr0464_i2_i3_callback_and_oneshot_guard_with_finalize() {
    assert_prints(
        r#"effect await-op
  ctl do-await(v : int) : int
type parked<e>
  Done(v : int)
  Waiting(
    res : int -> e parked<e>,
    sh  : int -> e parked<e>,
    fin : () -> e parked<e>
  )
fun run-outer(action : () -> <await-op,console,exn> int) : <console,exn> int
  with fun do-await(v)
    println("outer " ++ show(v))
    v + 1000
  val p =
    with raw ctl do-await(v)
      println("inner " ++ show(v))
      Waiting(
        fn(r) rcontext.resume(r),
        fn(r) rcontext.resume-shallow(r),
        fn() rcontext.finalize(Done(99))
      )
    Done(action())
  match p
    Done(v) -> v
    Waiting(_, sh, _) -> match sh(7)
      Done(v) -> v
      Waiting(_, _, _) -> -1
fun main()
  // Callback `fn(r) rcontext.resume-shallow(r)` delivers the second op to the outer handler.
  val r = run-outer fn()
    val a = do-await(1)
    val b = do-await(2)
    a + b
  println(r)

  // `finalize` still runs nested `finally` blocks inner-to-outer and skips post-op code.
  val p =
    with raw ctl do-await(v)
      Waiting(
        fn(x) rcontext.resume(x),
        fn(x) rcontext.resume-shallow(x),
        fn() rcontext.finalize(Done(77))
      )
    Done(
      finally(fn() println("outer-fin"))
        finally(fn() println("inner-fin"))
          val x = do-await(1)
          println("post-op")
          x
    )
  val canceled = match p
    Done(v) -> v
    Waiting(_, _, fin) -> match fin()
      Done(v) -> v
      Waiting(_, _, _) -> -1
  println(canceled)

  // After `finalize` consumes the capture, `resume-shallow` and `resume` both fail without re-running.
  val after-sh = try(fn(e) { println("sh-consumed:" ++ e.message); -2 })
    match p
      Done(v) -> v
      Waiting(_, sh, _) -> match sh(1)
        Done(v) -> v
        Waiting(_, _, _) -> -1
  val after-re = try(fn(e) { println("re-consumed:" ++ e.message); -3 })
    match p
      Done(v) -> v
      Waiting(res, _, _) -> match res(1)
        Done(v) -> v
        Waiting(_, _, _) -> -1
  println(after-sh)
  println(after-re)
"#,
        "inner 1\nouter 2\n1009\ninner-fin\nouter-fin\n77\nsh-consumed:raw continuation already consumed\nre-consumed:raw continuation already consumed\n-2\n-3\n",
    );
}

#[test]
fn adr0464_i1_resume_shallow_retargets_masked_effect_across_generations() {
    assert_prints(
        r#"effect other
  fun get-other() : int

effect await-op
  ctl step(label : string) : int

fun run-gen(cb : ref<global, maybe<int -> <other,console,exn> ()>>, action : () -> <await-op,other,console,exn> ()) : <other,console,exn> ()
  with fun get-other() 99
  with raw ctl step(label)
    println("handle " ++ label)
    mask<other>
      println("other=" ++ get-other().show)
      cb := Just(fn(v) run-gen(cb, fn() rcontext.resume-shallow(v)))
    ()
  action()

fun main()
  with fun get-other() 1
  with fun step(_) -1
  val cb : ref<global, maybe<int -> <other,console,exn> ()>> = ref(Nothing)
  // Using `mask<await-op>` activates dynamic marker keying on `run-gen`'s `CaptureCont` handler.
  val _ = mask<await-op> { 0 }
  run-gen(cb, fn()
    finally(fn() println("fin"), fn()
      val a = step("1")
      println("a=" ++ a.show)
      val b = step("2")
      println("b=" ++ b.show)
    )
  )
  match !cb
    Just(f) -> f(10)
    Nothing -> ()
  match !cb
    Just(f) -> f(20)
    Nothing -> ()
  println("done")
"#,
        "handle 1\nother=1\na=10\nhandle 2\nother=1\nb=20\nfin\ndone\n",
    );
}
