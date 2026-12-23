//! Root ADR 0185: Haskell's `Integer` is exact beyond 4096 bits.

use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, assert_wasip1};

/// The expected output is that of GHC 9.10.3. The program starts with the bound of golem's
/// `intLimit`.
#[test]
fn adr0185_a6_integer_beyond_4096_bits_matches_ghc() {
    let src = include_str!("fixtures/adr0185/Main.hs");
    let expected = include_str!("fixtures/adr0185/Main.out");
    let mods = compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, expected);
    assert_wasip1(&mods, expected);
}
