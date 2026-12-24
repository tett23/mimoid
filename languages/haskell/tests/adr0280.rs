//! Root ADR 0280: a derived `Ord` compares the last field with the operator itself, as GHC does.
//!
//! The programs in `fixtures/adr0280` have the output of GHC, which is the same in 9.14.1 and
//! 9.10.3.

use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

fn check(source: &str, expected: &str) {
    let mods = compile_program(&[SourceText::utf8("Main.hs", source)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0280_i1_nested_nan_matches_ghc() {
    check(
        include_str!("fixtures/adr0280/Nested.hs"),
        include_str!("fixtures/adr0280/Nested.out"),
    );
}

#[test]
fn adr0280_i1_random_types_match_ghc() {
    check(
        include_str!("fixtures/adr0280/Random.hs"),
        include_str!("fixtures/adr0280/Random.out"),
    );
}

#[test]
fn adr0280_i2_down_matches_ghc() {
    check(
        include_str!("fixtures/adr0280/Down.hs"),
        include_str!("fixtures/adr0280/Down.out"),
    );
}

#[test]
fn adr0280_i3_stops_at_the_deciding_field() {
    check(
        include_str!("fixtures/adr0280/Lazy.hs"),
        include_str!("fixtures/adr0280/Lazy.out"),
    );
}
