//! ADR 0060: grammar gaps found by the library trial (Koka).

use mimoid_koka::lower::{FRONTEND, parse};
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{assert_cst_snapshot, assert_e2e_wasm_and_native};
use std::path::Path;

fn compile(src: &str) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("main.kk"), src)])
}

const OVERRIDE: &str = "effect ask
  fun ask-int(): int

fun twice(): ask int
  ask-int() * 2

fun main()
  with fun ask-int() 10
  with override<ask>
    fun ask-int() 21
  println(twice())
";

#[test]
fn adr0060_i1_koka_with_override_and_an_effect() {
    parse(OVERRIDE).expect("parse");
    let mods = compile(OVERRIDE).expect("compile");
    assert_e2e_wasm_and_native(&mods, "42\n");
}

#[test]
fn adr0060_i2_koka_with_override_and_an_effect_prints_like_without() {
    let plain = OVERRIDE.replace("override<ask>", "override");
    let mods = compile(&plain).expect("compile");
    assert_e2e_wasm_and_native(&mods, "42\n");
}

#[test]
fn adr0060_i1_koka_with_override_and_a_nested_effect_parses() {
    let src = "effect test<e>
  fun gen-id(): int

fun group(f: () -> <test<e>|e> ()): <test<e>|e> ()
  with override<some<e> test<e>>
    fun gen-id() gen-id()
  f()
";
    parse(src).expect("parse");
}

// As in `std/time/timezone.kk`: the '}' at the column of `fn` closes the lambda's line.
const TRAILING_LAMBDA: &str = "fun attempt(a: () -> int, h: (int) -> int): int
  h(a())

fun main()
  val r = (attempt
      20

    fn(x)
      x + 22
    })
  println(r)
";

#[test]
fn adr0060_i1_koka_lambda_after_an_indented_block_in_parentheses() {
    parse(TRAILING_LAMBDA).expect("parse");
    compile(TRAILING_LAMBDA).expect("compile");
}

#[test]
fn adr0060_i2_koka_lambda_after_an_indented_block_lowers_like_braces() {
    let braces = "fun attempt(a: () -> int, h: (int) -> int): int
  h(a())

fun main()
  val r = (attempt { 20 } fn(x) { x + 22 })
  println(r)
";
    // ADR 0063 (A3): both forms print the value of the call, not only the same IR.
    let mods = compile(TRAILING_LAMBDA).expect("compile");
    assert_e2e_wasm_and_native(&mods, "42\n");
    let braces_mods = compile(braces).expect("compile");
    assert_e2e_wasm_and_native(&braces_mods, "42\n");
}

#[test]
fn adr0060_i3_koka_existing_e2e_sources_keep_their_cst() {
    assert_cst_snapshot(
        parse,
        include_str!("e2e.rs"),
        include_str!("adr0060_cst.txt"),
    );
}
