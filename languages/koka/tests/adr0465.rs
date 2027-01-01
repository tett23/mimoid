//! ADR 0465: allow multi-shot `rcontext.resume` and `rcontext.resume-shallow` for ordinary Koka
//! `raw ctl`, while keeping `finalize` and post-`finalize` guards.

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
fn adr0465_i1_i2_multishot_resume_preserves_heap_values_and_finally() {
    assert_prints(
        r#"effect read-sig
  ctl get-sig(label : string) : int

type box-pair
  BoxPair(items : list<string>, value : int)

fun main()
  val cell = ref(1)
  val saved : ref<global, list<() -> <console,exn> box-pair>> = ref([])
  val first =
    with raw ctl get-sig(label)
      saved := Cons(fn() rcontext.resume(!cell), !saved)
      rcontext.resume(!cell)
    val base = ["sig", "base"]
    finally(fn() println("fin:" ++ base.join("+")))
      val x = get-sig("sig")
      BoxPair(Cons(x.show, base), x * 10)
  println(first.items.join(",") ++ "=" ++ first.value.show)
  val k = match !saved
    Cons(f, _) -> f
    Nil -> fn() BoxPair([], -1)
  cell := 2
  val second = k()
  println(second.items.join(",") ++ "=" ++ second.value.show)
  cell := 3
  val third = k()
  println(third.items.join(",") ++ "=" ++ third.value.show)
"#,
        "fin:sig+base\n1,sig,base=10\nfin:sig+base\n2,sig,base=20\nfin:sig+base\n3,sig,base=30\n",
    );
}

#[test]
fn adr0465_i1_i3_i4_multishot_shallow_and_finalize_guards() {
    assert_prints(
        r#"effect step
  ctl next(n : int) : int

type parked<e>
  Done(v : int)
  Waiting(
    res : int -> e parked<e>,
    sh  : int -> e parked<e>,
    fin : () -> e parked<e>
  )

fun run-shallow-twice() : <console,exn> string
  with fun next(n)
    n + 100
  val p =
    with raw ctl next(n)
      Waiting(
        fn(v) rcontext.resume(v),
        fn(v) rcontext.resume-shallow(v),
        fn() rcontext.finalize(Done(99))
      )
    val a = next(1)
    val b = next(2)
    Done(a + b)
  val r1 = match p
    Done(v) -> v
    Waiting(_, sh, _) -> match sh(10)
      Done(v) -> v
      Waiting(_, _, _) -> -1
  val r2 = match p
    Done(v) -> v
    Waiting(_, sh, _) -> match sh(20)
      Done(v) -> v
      Waiting(_, _, _) -> -1
  // After `resume-shallow`, `finalize` is rejected with a real Koka Exception.
  val after-res-fin = try(fn(e) { println("res-fin:" ++ e.message); -2 })
    match p
      Done(v) -> v
      Waiting(_, _, fin) -> match fin()
        Done(v) -> v
        Waiting(_, _, _) -> -1
  r1.show ++ "," ++ r2.show ++ "," ++ after-res-fin.show

fun main()
  println(run-shallow-twice())

  // After `finalize`, `resume`, `resume-shallow`, and `finalize` are all rejected.
  val q =
    with raw ctl next(n)
      Waiting(
        fn(v) rcontext.resume(v),
        fn(v) rcontext.resume-shallow(v),
        fn() rcontext.finalize(Done(77))
      )
    Done(
      finally(fn() println("q-fin"))
        next(1)
    )
  val qf = match q
    Done(v) -> v
    Waiting(_, _, fin) -> match fin()
      Done(v) -> v
      Waiting(_, _, _) -> -1
  println(qf)
  val q1 = try(fn(e) { println("fin-res:" ++ e.message); -3 })
    match q
      Done(v) -> v
      Waiting(res, _, _) -> match res(1)
        Done(v) -> v
        Waiting(_, _, _) -> -1
  val q2 = try(fn(e) { println("fin-sh:" ++ e.message); -4 })
    match q
      Done(v) -> v
      Waiting(_, sh, _) -> match sh(1)
        Done(v) -> v
        Waiting(_, _, _) -> -1
  val q3 = try(fn(e) { println("fin-fin:" ++ e.message); -5 })
    match q
      Done(v) -> v
      Waiting(_, _, fin) -> match fin()
        Done(v) -> v
        Waiting(_, _, _) -> -1
  println(q1.show ++ "," ++ q2.show ++ "," ++ q3.show)
"#,
        "res-fin:raw continuation already consumed\n112,122,-2\nq-fin\n77\nfin-res:raw continuation already consumed\nfin-sh:raw continuation already consumed\nfin-fin:raw continuation already consumed\n-3,-4,-5\n",
    );
}
