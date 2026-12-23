//! ADR 0233: prefix negation is an operator of precedence 6. The `.expected` files hold what
//! GHC 9.10.3 prints. `src/types.rs` tests the other groupings.

use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

fn assert_program(src: &str, expected: &str) {
    let mods = compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, expected);
}

fn compile_error(expr: &str) -> String {
    let src = format!("module Main where\nmain :: IO ()\nmain = print ({expr})\n");
    compile_program(&[SourceText::utf8("Main.hs", &src)]).expect_err(expr)
}

#[test]
fn adr0233_i2_negation_matches_ghc() {
    assert_program(
        include_str!("fixtures/adr0233/negation.hs"),
        include_str!("fixtures/adr0233/negation.expected"),
    );
}

#[test]
fn adr0233_i6_redefined_minus_matches_ghc() {
    assert_program(
        include_str!("fixtures/adr0233/unboxed.hs"),
        include_str!("fixtures/adr0233/unboxed.expected"),
    );
}

#[test]
fn adr0233_i3_mixed_negation_is_an_error() {
    for (expr, op) in [("7 + -3", "+"), ("(+ -2) 3", "+")] {
        let message = format!("cannot mix prefix negation and '{op}' without parentheses");
        let err = compile_error(expr);
        assert!(err.contains(&message), "{expr}: {err}");
    }
}
