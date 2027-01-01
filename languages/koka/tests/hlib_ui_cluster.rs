//! Regression tests for Koka popular-lib cluster fixes:
//! - Parameterized effect-row type argument propagation into deferred callbacks
//!   (`HeikoRibberink/koka-hlib :: hlib/patterns/generator.kk:68:14`).
//! - Disambiguating overloaded bare `IdCon` receivers in dot chains such as `size.o(elem)`
//!   (`HeikoRibberink/koka-ui :: components/flex.kk:26:47`).
//! - Tail function calls passing closures calling `resume` in ordinary `ctl` clauses via
//!   `HandlerKind::CaptureCont` (`LitFill/util-kk :: example.kk:57:34`).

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
fn parameterized_effect_row_propagates_to_chained_foreach_callback() {
    assert_prints(
        r#"import std/core/undiv

effect<a> ctl yield(x : a) : ()

type generated<a,b,e>
  Final(ret : b)
  Next(elem : a, next : (() -> e generated<a,b,e>))

fun yielder/generator(yielder : () -> <yield<a>|e> b) : (() -> e generated<a,b,e>)
  fn()
    handle(yielder)
      ctl yield(x)
        Next(x, fn() resume(()))
      return(x)
        Final(x)

fun iter/generator(iter : ((a) -> <yield<a>|e> ()) -> <yield<a>|e> b) : (() -> e generated<a,b,e>)
  yielder/generator(fn() iter(yield))

fun foreach(gen : (() -> e generated<a,b,e>), f : (a) -> e ()) : e b
  match gen()
    Next(elem, next) ->
      f(elem)
      next.pretend-decreasing.foreach(f)
    Final(ret) -> ret

fun main()
  generator
    yield(1)
    yield(2)
    yield(3)
  .foreach(_.show.println)
"#,
        "1\n2\n3\n",
    );
}

#[test]
fn overloaded_bare_receiver_in_dot_compose_disambiguates_by_callee_type() {
    assert_prints(
        r#"effect canvas
  fun size() : (int, int)

type ui-elem
  UiElem
    size : (int, int)
    label : string

type flex-child
  FlexChild
    grow : int
    elem : ui-elem

fun main()
  val children = [
    FlexChild(0, UiElem((2, 3), "a")),
    FlexChild(1, UiElem((4, 5), "b"))
  ]
  val sizes : list<(int, int)> = children.map(size.o(elem))
  sizes.foreach fn((w, h))
    println(w.show ++ "x" ++ h.show)
"#,
        "2x3\n4x5\n",
    );
}

#[test]
fn tail_call_closure_calling_resume_supports_multishot_amb() {
    assert_prints(
        r#"effect amb
  ctl amb(xs : list<a>) : a
  ctl fail() : b

fun solutions(action : () -> <amb|e> a) : e list<a>
  with handler
    return(x) [x]
    ctl fail() []
    ctl amb(xs) xs.flatmap(fn(x) resume(x))
  action()

fun pythag(n : int) : amb (int, int, int)
  val a = amb(list(1, n))
  val b = amb(list(a, n))
  val c = amb(list(b, n))
  if a * a + b * b != c * c then fail()
  (a, b, c)

fun main()
  val triples = solutions { pythag(10) }
  triples.foreach fn((a, b, c))
    println(a.show ++ "," ++ b.show ++ "," ++ c.show)
"#,
        "3,4,5\n6,8,10\n",
    );
}
