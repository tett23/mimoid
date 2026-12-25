//! ADR 0305: operators, comparisons and the text of values are chosen by their type.
//!
//! The expected lines are the output of Scala 3.5.0.

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{
    assert_e2e_ends_with, assert_e2e_stops_after, assert_e2e_without_and_with_optimization,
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

#[test]
fn adr0305_i1_values_keep_their_type_through_generic_positions() {
    check(
        include_str!("adr0305/inferred.scala"),
        include_str!("adr0305/inferred.out"),
    );
}

/// The types of the branches and of the elements differ, and functions need each other's result.
#[test]
fn adr0305_i6_a_failed_unification_does_not_reject_the_program() {
    check(
        include_str!("adr0305/unified.scala"),
        include_str!("adr0305/unified.out"),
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

/// The values of `Any` and of the union types, and the literals that they are compared with.
#[test]
fn adr0305_i5_an_any_keeps_the_type_of_its_value() {
    check(
        include_str!("adr0305/any.scala"),
        include_str!("adr0305/any.out"),
    );
    check(
        include_str!("adr0305/unions.scala"),
        include_str!("adr0305/unions.out"),
    );
}

/// The functions and the instances get the types of their type parameters.
#[test]
fn adr0305_i1_type_parameters_have_a_type_when_the_program_runs() {
    check(
        include_str!("adr0305/type_params.scala"),
        include_str!("adr0305/type_params.out"),
    );
    check(
        include_str!("adr0305/kept_types.scala"),
        include_str!("adr0305/kept_types.out"),
    );
    check(
        include_str!("adr0305/type_calls.scala"),
        include_str!("adr0305/type_calls.out"),
    );
    check(
        include_str!("adr0305/type_classes.scala"),
        include_str!("adr0305/type_classes.out"),
    );
    check(
        include_str!("adr0305/givens.scala"),
        include_str!("adr0305/givens.out"),
    );
    check(
        include_str!("adr0305/by_name.scala"),
        include_str!("adr0305/by_name.out"),
    );
}

/// `if b then 1 else 2.0` is a `Double` only where the context does not need another type.
#[test]
fn adr0305_i1_the_branches_have_one_type() {
    check(
        include_str!("adr0305/branches.scala"),
        include_str!("adr0305/branches.out"),
    );
    check(
        include_str!("adr0305/numbers.scala"),
        include_str!("adr0305/numbers.out"),
    );
    check(
        include_str!("adr0305/constants.scala"),
        include_str!("adr0305/constants.out"),
    );
}

#[test]
fn adr0305_i5_a_string_that_is_null_matches_no_literal() {
    check(
        include_str!("adr0305/null_strings.scala"),
        include_str!("adr0305/null_strings.out"),
    );
}

/// The elements of a collection and the results of a function keep their form (section 4).
#[test]
fn adr0305_i1_a_wider_element_type_stops_the_program() {
    for (body, message) in [
        (
            "val xs = List(1, 2); all(@xs)",
            "unsupported conversion from `List[Int]` to `List[Any]`",
        ),
        (
            "val f = (x: Int) => x; call(@f)",
            "unsupported conversion from `Int => Int` to `Int => Any`",
        ),
        (
            "(Some(1): Any) match { case @Some(x) => println(x); case _ => () }",
            "unsupported conversion from `Option[Int]` to `Option[Any]`",
        ),
    ] {
        let source = format!(
            r#"object Main {{
  def all(xs: List[Any]): Unit = println(xs)
  def call(f: Int => Any): Unit = println(f(1))
  def main(args: Array[String]): Unit = {{
    all(List(1, "a"))
    {body}
  }}
}}
"#
        );
        let at = source.find('@').expect("a marked place");
        let column = at - source[..at].rfind('\n').expect("a line before");
        let source = source.replace('@', "");
        let mods =
            compile_program(&FRONTEND, &[(Path::new("Main.scala"), source.as_str())]).expect(body);
        let expected = format!("List(1, a)\nMain.scala:6:{column}: {message}\n");
        assert_e2e_stops_after(&mods, &expected);
    }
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
        let stderr = format!("Exception in thread \"main\" {text}\n");
        assert_e2e_ends_with(&mods, "start\n", &stderr, 1);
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

/// The program stops where it runs the form, and not before (section 6).
#[test]
fn adr0305_i4_unknown_members_and_forms_are_reported() {
    for (body, message) in [
        ("List(1, 2, 3).@@nope", "unsupported member `List.nope`"),
        ("List(1, 2).@@nosuch(3)", "unsupported member `List.nosuch`"),
        ("new Dog().@@bark", "unsupported member `Dog.bark`"),
        ("new Dog().@@bark(1)", "unsupported member `Dog.bark`"),
        ("size(List(1))", "cannot determine the type for `length`"),
        ("new @@Unknown(1)", "unsupported class `Unknown`"),
    ] {
        let source = format!(
            r#"class Dog
object Main {{
  def size[A](a: A): Int = a.@length
  def main(args: Array[String]): Unit = {{
    println("before")
    try {{ {body}; println("after") }} catch {{ case e: Throwable => println("caught") }}
  }}
}}
"#
        );
        let mark = if source.contains("@@") { "@@" } else { "@" };
        let at = source.find(mark).expect("a marked place");
        let line = source[..at].matches('\n').count() + 1;
        let column = at - source[..at].rfind('\n').expect("a line before");
        let source = source.replace('@', "");
        let mods =
            compile_program(&FRONTEND, &[(Path::new("Main.scala"), source.as_str())]).expect(body);
        let expected = format!("before\nMain.scala:{line}:{column}: {message}\n");
        assert_e2e_stops_after(&mods, &expected);
    }
}

/// A function with several parameters where a function gets one tuple, and the other way round.
#[test]
fn adr0305_i1_a_function_takes_the_elements_of_a_tuple() {
    check(
        include_str!("adr0305/parameters.scala"),
        include_str!("adr0305/parameters.out"),
    );
}

/// The operations, the conversions and the texts of `Float`.
#[test]
fn adr0305_i2_floats_have_single_precision() {
    check(
        include_str!("adr0305/floats.scala"),
        include_str!("adr0305/floats.out"),
    );
}
