//! ADR 0414: `mask<E>{ ... }` hides only the innermost active ordinary handler of `E`.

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
fn adr0414_i1_i2_masks_one_handler_across_calls() {
    assert_prints(
        r#"effect pair
  fun first() : int
  fun second() : int
effect other
  fun tag() : int
fun read-both() : <pair,other> int
  first() + second() + tag()
fun main()
  with fun tag() 100
  with handler
    fun first() 2
    fun second() 3
  with handler
    fun first() 44
    fun second() 55
  val before = read-both()
  val during = mask<pair>{ read-both() }
  val after = read-both()
  println(before)
  println(during)
  println(after)
"#,
        "199\n105\n199\n",
    );

    // Subtracts masked outer value from inner value (44 - 2 = 42).
    assert_prints(
        r#"effect ask
  fun get() : int
fun helper() : ask int
  get()
fun main()
  with fun get() 2
  with fun get() 44
  val r = get() - mask<ask>{ helper() }
  println(r)
"#,
        "42\n",
    );
}

#[test]
fn adr0414_i2_i3_preserves_mask_scope_when_leaving_and_resuming() {
    assert_prints(
        r#"effect ask
  fun get() : int
effect yield1
  ctl yield1() : ()
fun helper() : ask int
  get()
fun main()
  with fun get() 2
  with fun get() 44
  // New handler installed inside mask is selected normally; after exit, 44 returns.
  val nested = mask<ask>
    with fun get() 99
    helper()
  val after-nested = helper()
  // Exception unwinding out of mask does not leak the mask.
  val ex =
    with catch fn(e) helper()
    mask<ask>
      throw("leave")
  // Single resumption re-enters the masked extent and sees the outer handler (2).
  val resumed =
    with ctl yield1()
      resume(())
    mask<ask>
      yield1()
      helper()
  val after-resumed = helper()
  println(nested)
  println(after-nested)
  println(ex)
  println(resumed)
  println(after-resumed)
"#,
        "99\n44\n44\n2\n44\n",
    );
}

#[test]
fn adr0414_i4_preserves_other_handler_paths() {
    assert_prints(
        r#"effect ask
  fun get() : int
fun main()
  with fun get() 2
  with fun get() 44
  val v =
    finally(fn() println("fin"))
      val a = mask<div,console>{ get() }
      val b = mask<ask>{ get() }
      a + b
  println(v)
"#,
        "fin\n46\n",
    );
}

#[test]
fn adr0414_i4_masks_std_core_unhandled_effect_markers() {
    assert_prints(
        r#"fun main()
  val r = mask<ui>{ mask<net>{ mask<fsys>{ mask<blocking>{ mask<nmd>{ 42 } } } } }
  println(r)
"#,
        "42\n",
    );
}
