//! ADR 0197: `Control.Category`, `Control.Arrow` and the small modules. The expected outputs are
//! those of GHC 9.10.3.

use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

fn matches(source: &str, expected: &str) {
    let mods = compile_program(&[SourceText::utf8("Main.hs", source)])
        .expect("the program should compile");
    assert_e2e_wasm_and_native(&mods, expected);
}

/// The functions, and the default methods from the fewest methods that an instance can give.
#[test]
fn adr0197_i4_arrow_names_match_ghc() {
    matches(
        include_str!("fixtures/adr0197/arrow_names.hs"),
        include_str!("fixtures/adr0197/arrow_names.txt"),
    );
}

/// `Data.Bool`, `Data.Eq`, `Text.Show`, `unzip3` and the wrappers of `Control.Applicative`.
#[test]
fn adr0197_i4_small_modules_match_ghc() {
    matches(
        include_str!("fixtures/adr0197/small_modules.hs"),
        include_str!("fixtures/adr0197/small_modules.txt"),
    );
}
