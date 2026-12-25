//! ADR 0315: `for` calls the methods of the values it walks over, and infix names are calls.
//!
//! The expected lines are the output of Scala 3.5.0.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{
    assert_e2e_stops_after, assert_e2e_without_and_with_optimization,
};
use mimoid_scala3::lower::FRONTEND;
use std::path::Path;

fn compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("Main.scala"), source)])
}

fn check(source: &str, expected: &str) {
    assert_e2e_without_and_with_optimization(&compile(source).expect("compile"), expected);
}

fn program(statements: &str) -> String {
    format!("object Main {{\n  def main(a: Array[String]): Unit = {{\n{statements}\n  }}\n}}\n")
}

/// The rows of the tables of the ADR, and the order of the side effects.
#[test]
fn adr0315_i1_for_follows_the_specified_translation() {
    check(
        include_str!("adr0315/comprehensions.scala"),
        include_str!("adr0315/comprehensions.out"),
    );
}

/// Which methods of a class of the program a `for` calls.
#[test]
fn adr0315_i1_a_pattern_that_always_matches_has_no_filter() {
    check(
        include_str!("adr0315/calls.scala"),
        include_str!("adr0315/calls.out"),
    );
}

/// `return` in the body, the values and the guards of a `for` (ADR 0310, step 3).
#[test]
fn adr0315_i1_a_return_in_a_for_ends_the_def() {
    check(
        include_str!("adr0315/returns.scala"),
        include_str!("adr0315/returns.out"),
    );
}

/// The limits of `Int`, empty ranges, `by 0`, and the members of `Range` and `Vector`.
#[test]
fn adr0315_i2_ranges_stop_at_the_int_limits() {
    check(
        include_str!("adr0315/ranges.scala"),
        include_str!("adr0315/ranges.out"),
    );
}

#[test]
fn adr0315_i3_unknown_operators_and_targets_are_reported() {
    for (statements, error) in [
        (
            "val v = 3\nv += 1",
            "4:1: unsupported assignment target `v`",
        ),
        ("println(1 :+ 2)", "3:11: unsupported operator `:+`"),
    ] {
        let found = compile(&program(statements)).expect_err(statements);
        assert_eq!(found, format!("Main.scala:{error}"));
    }
    for (statements, message) in [
        ("1 nosuch 2", "3:3: unsupported member `Int.nosuch`"),
        (
            "for i <- 1L to 3L do println(i)",
            "3:13: unsupported member `Long.to`",
        ),
        (
            "def f[A](xs: List[A]) = xs.sum\nf(List(1))",
            "3:28: cannot determine the type for `sum`",
        ),
    ] {
        let mods = compile(&program(statements)).expect(statements);
        assert_e2e_stops_after(&mods, &format!("Main.scala:{message}\n"));
    }
}
