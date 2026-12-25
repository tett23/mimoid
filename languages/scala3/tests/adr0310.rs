//! ADR 0310: `return` ends the `def` around it.
//!
//! The expected lines are the output of Scala 3.5.0.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{assert_e2e_ends_with, assert_e2e_without_and_with_optimization};
use mimoid_scala3::lower::FRONTEND;
use std::path::Path;

fn compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("Main.scala"), source)])
}

fn check(source: &str, expected: &str) {
    let mods = compile(source).expect("compile");
    assert_e2e_without_and_with_optimization(&mods, expected);
}

/// The table and the examples of the ADR, and a million calls in `return count(…)`.
#[test]
fn adr0310_a1_programs_print_as_in_scala() {
    check(
        include_str!("adr0310/returns.scala"),
        include_str!("adr0310/returns.out"),
    );
}

/// Methods, local functions, `lazy val`, loops in closures and the lines after `return`.
#[test]
fn adr0310_i1_a_return_ends_the_def_around_it() {
    check(
        include_str!("adr0310/places.scala"),
        include_str!("adr0310/places.out"),
    );
}

#[test]
fn adr0310_i5_a_return_after_the_end_of_its_def_is_an_exception() {
    let mods = compile(include_str!("adr0310/ended.scala")).expect("compile");
    // ADR 0305, section 5: the end of an exception that nothing catches.
    let stderr = "Exception in thread \"main\" scala.runtime.NonLocalReturnControl\n";
    assert_e2e_ends_with(&mods, "1\n", stderr, 1);
}

#[test]
fn adr0310_i5_a_return_that_cannot_be_lowered_is_an_error() {
    for (line, column) in [
        ("  val a: Int = return 3", 16),
        ("  class C { val x = List(1).foreach(y => return y) }", 42),
        ("  def f(): Int = { try { 1 } finally { return 3 } }", 40),
    ] {
        let source =
            format!("object Main {{\n{line}\n  def main(a: Array[String]): Unit = ()\n}}\n");
        assert_eq!(
            compile(&source).expect_err(line),
            format!("Main.scala:2:{column}: unsupported return in this position")
        );
    }
}
