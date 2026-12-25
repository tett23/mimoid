//! ADR 0298: the arguments that Scala 3 takes by name (`x: => T`).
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

macro_rules! check_file {
    ($name:literal) => {
        let source = include_str!(concat!("adr0298/", $name, ".scala"));
        let expected = include_str!(concat!("adr0298/", $name, ".out"));
        assert_e2e_without_and_with_optimization(&compile(source).expect("compile"), expected);
    };
}

#[test]
fn adr0298_i1_unused_values_are_not_evaluated() {
    check_file!("unused");
}

/// An argument by name is computed at each use, and a `lazy val` once.
#[test]
fn adr0298_i2_values_are_evaluated_once() {
    check_file!("uses");
}

/// The values of `Any` and of unions keep their types when they are computed later.
#[test]
fn adr0298_i2_values_of_any_are_evaluated_at_each_use() {
    check_file!("any");
}

#[test]
fn adr0298_i3_errors_are_raised_where_the_value_is_used() {
    check_file!("errors");
}

/// A `return` in an argument by name leaves the `def` around it when the argument is used.
#[test]
fn adr0298_i3_returns_happen_where_the_value_is_used() {
    check_file!("returns");
}

#[test]
fn adr0298_i4_nested_values_are_forced_one_by_one() {
    check_file!("nested");
}

#[test]
fn adr0298_i6_unknown_lazy_forms_are_errors() {
    let twice = "def twice(x: => Int): Int = x + x\n";
    let lists = "def lists(c: Boolean)(x: => Int): Int = if c then x else 0\n";
    let method = "trait T { def m(x: => Int): Int = x }\n";
    for (before, source, expected) in [
        (
            "",
            "def f(g: (=> Int) => Int): Int = 1",
            "1:11: unsupported expression `FunArgType`",
        ),
        (
            "",
            "def f(using x: => Int): Int = x",
            "1:16: unsupported expression `ParamType`",
        ),
        (
            "",
            "case class C(x: => Int)",
            "1:17: unsupported expression `ParamType`",
        ),
        (
            "",
            "enum E { case A(x: => Int) }",
            "1:20: unsupported expression `ParamType`",
        ),
        (
            "",
            "extension (x: => Int) { def m: Int = x }",
            "1:15: unsupported expression `ParamType`",
        ),
        (
            twice,
            "def f(): Int => Int = twice",
            "2:23: unsupported expression `SimpleExpr`",
        ),
        (
            twice,
            "def f(): List[Int] = List(1).map(twice)",
            "2:34: unsupported expression `SimpleExpr`",
        ),
        (
            lists,
            "def f(): Int => Int = lists(true)",
            "2:28: unsupported expression `ArgumentExprs`",
        ),
        (
            method,
            "def f(): T = x => x + 1",
            "2:14: unsupported expression `FunParams`",
        ),
        (
            method,
            "class U extends T { def k(): Int = super.m(1) }",
            "2:36: unsupported expression `SimpleExpr0`",
        ),
    ] {
        let source = format!("{before}{source}\n@main def main(): Unit = println(0)\n");
        let error = compile(&source).expect_err(&source);
        assert_eq!(error, format!("Main.scala:{expected}"), "{source}");
    }
}

/// The program stops where it gives the argument, which is not computed (ADR 0298, section 4).
#[test]
fn adr0298_i6_an_unknown_callee_stops_the_program() {
    let source = r#"class C { def m(x: => Int): Int = 0 }
def call[A](a: A): Int = a.m({ println("ev"); 1 })
@main def main(): Unit = {
  println("before")
  println(call(new C))
}
"#;
    let mods = compile(source).expect("compile");
    let expected = "before\nMain.scala:2:30: cannot determine the type for `=>`\n";
    assert_e2e_stops_after(&mods, expected);
}

/// The lists of a million values, the classes and the other places that take an argument by name.
#[test]
fn adr0298_a3_long_lists_and_all_places_print_as_in_the_reference() {
    check_file!("forms");
}
