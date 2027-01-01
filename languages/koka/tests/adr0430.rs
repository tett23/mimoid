//! ADR 0430: keep ordinary Koka `ctl` resumptions in returned closures (and returned constructors),
//! reusing `HandlerKind::CaptureCont`.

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
fn adr0430_i1_i2_a1_resumes_returned_closure_in_order() {
    assert_prints(
        r#"effect gen
  ctl yield(x : int) : ()

type stream<e>
  Done
  More(value : int, next : () -> e stream<e>)

fun make-stream(action : () -> <gen,console> ()) : console stream<console>
  with handler
    return(_) Done
    ctl yield(x)
      More(x, fn() resume(()))
  action()

fun main()
  val s = make-stream fn()
    println("before")
    yield(1)
    println("resumed")
    yield(2)
    println("end")
  println("stored")
  match s
    Done -> println("done")
    More(v, next) ->
      println("first=" ++ v.show)
      match next()
        Done -> println("done")
        More(v2, _) -> println("second=" ++ v2.show)
      // Sequential second call starts right after the first yield again.
      match next()
        Done -> println("done")
        More(v2, _) -> println("replay=" ++ v2.show)
"#,
        "before\nstored\nfirst=1\nresumed\nsecond=2\nresumed\nreplay=2\n",
    );
}

#[test]
fn adr0430_i3_releases_uninvoked_continuation() {
    assert_prints(
        r#"effect gen
  ctl yield(x : int) : ()

type stream<e>
  Done
  More(value : int, next : () -> e stream<e>)

fun make-stream(action : () -> <gen,console> ()) : console stream<console>
  with handler
    return(_) Done
    ctl yield(x)
      More(x, fn() resume(()))
  action()

fun main()
  val s = make-stream fn()
    println("start")
    val items = ["a", "b", "c"]
    yield(items.length)
    println("must-not-run")
  match s
    Done -> println("done")
    More(v, _) -> println("dropped=" ++ v.show)
"#,
        "start\ndropped=3\n",
    );
}

#[test]
fn adr0430_i4_a3_rejects_captured_pending_finalizer() {
    let source = r#"effect gen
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
"#;
    let err = compile(source).expect_err("expected handler with finally to reject escaping resume");
    assert!(
        err.contains("`resume` inside a function value is not supported"),
        "unexpected error: {err}"
    );
}
