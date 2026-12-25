//! ADR 0305: operators, comparisons and the text of values are chosen by their type.
//!
//! The expected lines are the output of Scala 3.5.0.

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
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
