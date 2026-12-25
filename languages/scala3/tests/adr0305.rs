//! ADR 0305: operators, comparisons and the text of values are chosen by their type.
//!
//! The expected lines are the output of Scala 3.5.0.

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{
    assert_e2e_without_and_with_optimization, outputs_wasm_and_native,
};
use mimoid_scala3::lower::FRONTEND;
use std::path::Path;

/// Compare the output of the program `source` with `expected`.
fn check(source: &str, expected: &str) {
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.scala"), source)]).expect("compile");
    assert_e2e_without_and_with_optimization(&mods, expected);
}

#[test]
fn adr0305_i1_strings_are_ordered_by_utf16_units() {
    check(
        include_str!("adr0305/order.scala"),
        include_str!("adr0305/order.out"),
    );
}

/// The part of stage 1 that needs no inference: the written types and the literals.
#[test]
fn adr0305_i1_strings_booleans_and_characters_keep_their_type() {
    check(
        include_str!("adr0305/known.scala"),
        include_str!("adr0305/known.out"),
    );
}

#[test]
fn adr0305_i1_the_library_orders_strings() {
    check(
        include_str!("adr0305/ordering.scala"),
        include_str!("adr0305/ordering.out"),
    );
}

/// The expected lines are the output of Scala 3.5.0 on Java 21.
#[test]
fn adr0305_i2_doubles_print_as_in_scala() {
    check(
        include_str!("adr0305/doubles.scala"),
        include_str!("adr0305/doubles.out"),
    );
}

#[test]
fn adr0305_i5_typed_patterns_select_by_the_type() {
    check(
        include_str!("adr0305/typed.scala"),
        include_str!("adr0305/typed.out"),
    );
}

/// The first line that Scala 3.5.0 writes to the standard error, without the stack trace.
#[test]
fn adr0305_i5_an_uncaught_exception_ends_the_program_with_its_text() {
    for (thrown, text) in UNCAUGHT {
        let source = format!(
            r#"package a.b
class Top(m: String) extends Exception(m)
case class Case(n: Int) extends Exception("case " + n)
object Main {{
  class In extends Error("in")
  class Named extends Exception("m") {{ override def toString: String = "named" }}
  def main(args: Array[String]): Unit = {{
    println("start")
    try {{ {thrown} }} catch {{ case e: IllegalArgumentException => println("wrong") }}
    println("end")
  }}
}}
"#
        );
        let source = [(Path::new("Main.scala"), source.as_str())];
        let mods = compile_program(&FRONTEND, &source).expect(thrown);
        for out in outputs_wasm_and_native(&mods) {
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert_eq!(
                stderr,
                format!("Exception in thread \"main\" {text}\n"),
                "{thrown}: {out:?}"
            );
            assert_eq!(out.stdout, b"start\n", "{thrown}");
            assert_eq!(out.status.code(), Some(1), "{thrown}");
        }
    }
}

const UNCAUGHT: &[(&str, &str)] = &[
    (
        "throw new RuntimeException(\"abc\")",
        "java.lang.RuntimeException: abc",
    ),
    (
        "throw new NoSuchElementException(\"n\")",
        "java.util.NoSuchElementException: n",
    ),
    ("throw new RuntimeException()", "java.lang.RuntimeException"),
    (
        "throw new RuntimeException(\"\")",
        "java.lang.RuntimeException: ",
    ),
    ("throw new Top(\"t\")", "a.b.Top: t"),
    ("throw Case(3)", "a.b.Case: case 3"),
    ("throw new In", "a.b.Main$In: in"),
    ("throw new Named", "named"),
    ("throw new Exception(\"anon\") {}", "a.b.Main$$anon$1: anon"),
    (
        "???",
        "scala.NotImplementedError: an implementation is missing",
    ),
    (
        "assert(false)",
        "java.lang.AssertionError: assertion failed",
    ),
];
