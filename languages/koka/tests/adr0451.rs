//! ADR 0451: `mask<exn>{ ... }` excludes only the innermost active exception handler.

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
fn adr0451_i1_i2_a1_uses_outer_handler_for_masked_raise() {
    assert_prints(
        r#"fun fail(msg : string) : exn int
  throw(msg)
fun inner-test(masked : bool) : int
  with catch fn(e) 42
  with catch fn(e) 11
  if masked
  then mask<exn>{ fail("boom") }
  else fail("boom")
fun main()
  println(inner-test(True))
  println(inner-test(False))
"#,
        "42\n11\n",
    );
}

#[test]
fn adr0451_i2_i3_a2_restores_and_unwinds_exception_scope() {
    // New handler inside mask catches normally; after mask exits, original handler catches;
    // nested mask skips two handlers; finally runs inner-to-outer and preserves exception message.
    assert_prints(
        r#"fun main()
  // New handler installed inside mask<exn> still catches.
  val a =
    with catch fn(e) 1
    with catch fn(e) 2
    mask<exn>
      with catch fn(e) 3
      throw("inside")
  // After mask<exn> finishes, the inner handler is active again.
  val b =
    with catch fn(e) 1
    with catch fn(e) 2
    val _ = mask<exn>
      println("in-mask")
      0
    throw("after")
  // Nested mask<exn> skips both inner handlers and reaches the outermost one.
  val c =
    with catch fn(e) 100
    with catch fn(e) 200
    with catch fn(e) 300
    mask<exn>
      mask<exn>
        throw("deep")
  // Finally runs inner-to-outer and original exception message is preserved.
  val d =
    with catch fn(e) { println("outer " ++ e.message); 7 }
    with catch fn(e) { println("inner " ++ e.message); 8 }
    mask<exn>
      finally(fn() println("fin-outer"))
        finally(fn() println("fin-inner"))
          throw("orig")
  // Entering mask<exn> alone does not trigger finalizers.
  val e =
    with catch fn(ex) 9
    finally(fn() println("fin-exit"))
      mask<exn>
        println("masked-body")
        5
  println(a)
  println(b)
  println(c)
  println(d)
  println(e)
"#,
        "in-mask\nfin-inner\nfin-outer\nouter orig\nmasked-body\nfin-exit\n3\n2\n100\n7\n5\n",
    );
}
