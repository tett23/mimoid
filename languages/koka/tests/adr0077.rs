//! ADR 0077: Koka explicit closing brace `}` for implicit blocks (`BlockI`).
//! One test per row of the boundary table; runnable rows verify both native and Wasm.

use mimoid_koka::lower::{FRONTEND, parse};
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn assert_prints(src: &str, expected: &str) {
    let mods = compile_program(&FRONTEND, &[(Path::new("main.kk"), src)]).expect("compile program");
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0077_i1_explicit_close_brace_closes_implicit_block() {
    let main = r#"fun wrap(f : () -> int) : int
  f()

fun make(n : int) : int
  n

val x = wrap
 make(
  42
  )}

fun main()
  println(x)
"#;
    assert_prints(main, "42\n");
}

#[test]
fn adr0077_i2_outer_explicit_brace_keeps_its_close_brace() {
    let main = r#"fun apply(f : () -> int) : int
  f()

fun wrap(f : () -> int) : int
  f()

fun main()
  val res = apply {
    val a = wrap
      7
    a
  }
  println(res)
"#;
    assert_prints(main, "7\n");
}

#[test]
fn adr0077_i3_explicit_open_brace_without_close_brace_still_fails() {
    let bad = "fun f() {\n  1\nfun main()\n  println(1)\n";
    parse(bad).expect_err("explicit `{` without `}` must remain a syntax error");
}
