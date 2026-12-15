//! ADR 0060: grammar gaps found by the library trial (Scala 3).

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{assert_cst_snapshot, assert_e2e_wasm_and_native};
use mimoid_scala3::lower::{FRONTEND, parse};
use std::path::Path;

fn compile(src: &str) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("M.scala"), src)])
}

fn assert_prints_like(src: &str, existing: &str, expected: &str) {
    parse(src).expect("parse");
    let mods = compile(src).expect("compile");
    assert_eq!(Ok(mods.clone()), compile(existing));
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0060_i1_scala3_with_in_a_parameter_type() {
    let src = "object M {
  def f(x: Int with Int): Int = x + 41
  def main(args: Array[String]): Unit = println(f(1))
}
";
    assert_prints_like(src, &src.replace(" with ", " & "), "42\n");
}

#[test]
fn adr0060_i1_scala3_with_in_val_type_alias_and_bound() {
    let src = "object M {
  type T = Int with Int
  def id[U <: Int with Int](u: U): U = u
  def main(args: Array[String]): Unit = {
    val x: Int with Int = 41
    val y: T = id(x) + 1
    println(y)
  }
}
";
    assert_prints_like(src, &src.replace(" with ", " & "), "42\n");
}

const ARGS_ON_NEXT_LINES: &str = "object M {
  def g(a: Int, b: Int): Int = a + b
  def h(b: Int, c: Int): Int => Int = (d: Int) => b * c + d
  def main(args: Array[String]): Unit = {
    println(g(1,
      h (2, 3)
      (4)))
  }
}
";

#[test]
fn adr0060_i1_scala3_arguments_on_the_next_line_in_parentheses() {
    let one_line =
        ARGS_ON_NEXT_LINES.replace("g(1,\n      h (2, 3)\n      (4)))", "g(1, h (2, 3)(4)))");
    assert_prints_like(ARGS_ON_NEXT_LINES, &one_line, "11\n");
}

#[test]
fn adr0060_i1_scala3_block_argument_on_the_next_line_in_parentheses() {
    let src = "object M {
  def g(a: Int, b: Int): Int = a + b
  def h(b: Int, c: Int): Int => Int = (d: Int) => b * c + d
  def main(args: Array[String]): Unit = {
    println(g(1,
      h (2, 3)
      { 4 }))
  }
}
";
    let one_line = src.replace(
        "g(1,\n      h (2, 3)\n      { 4 }))",
        "g(1, h (2, 3){ 4 }))",
    );
    // ADR 0063 (A3): both forms print the value of the call, not only the same IR.
    assert_prints_like(src, &one_line, "11\n");
}

#[test]
fn adr0060_i3_scala3_existing_e2e_sources_keep_their_cst() {
    assert_cst_snapshot(
        parse,
        include_str!("e2e.rs"),
        include_str!("adr0060_cst.txt"),
    );
}
