//! ADR 0197: the names of `Control.Monad`.

use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

/// The expected output is that of GHC 9.10.3.
#[test]
fn adr0197_i4_guard_matches_ghc() {
    let source = include_str!("fixtures/adr0197/guard.hs");
    let mods = compile_program(&[SourceText::utf8("Main.hs", source)])
        .expect("the program should compile");
    assert_e2e_wasm_and_native(&mods, include_str!("fixtures/adr0197/guard.txt"));
}
