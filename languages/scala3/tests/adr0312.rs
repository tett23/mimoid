//! ADR 0312: the numbers and the bounds of Scala.
//!
//! The expected lines are the output of Scala 3.5.0 on Java 21.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{assert_e2e_ends_with, assert_e2e_without_and_with_optimization};
use mimoid_scala3::lower::FRONTEND;
use std::path::Path;

fn compile(source: &str) -> Vec<FrontendCoreModule> {
    compile_program(&FRONTEND, &[(Path::new("Main.scala"), source)]).expect("compile")
}

macro_rules! check_file {
    ($name:literal) => {
        assert_e2e_without_and_with_optimization(
            &compile(include_str!(concat!("adr0312/", $name, ".scala"))),
            include_str!(concat!("adr0312/", $name, ".out")),
        )
    };
}

#[test]
fn adr0312_i1_integers_wrap_at_their_width() {
    check_file!("integers");
}

#[test]
fn adr0312_i2_big_integers_are_exact() {
    check_file!("bigint");
}

#[test]
fn adr0312_i3_an_index_out_of_bounds_is_an_exception() {
    check_file!("bounds");
}

#[test]
fn adr0312_i3_an_exception_that_no_handler_takes_ends_the_program() {
    // ADR 0305, section 5: the end of an exception that nothing catches.
    let stderr = "Exception in thread \"main\" java.lang.ArithmeticException: / by zero\n";
    let mods = compile(include_str!("adr0312/ended.scala"));
    assert_e2e_ends_with(&mods, "1\n", stderr, 1);
}

#[test]
fn adr0312_i4_strings_are_read_as_java_reads_them() {
    check_file!("strings");
}

#[test]
fn adr0312_a1_programs_use_the_numbers_in_all_places() {
    check_file!("programs");
}

#[test]
fn adr0312_i1_rounding_gives_the_upper_of_two_near_integers() {
    check_file!("rounding");
}
