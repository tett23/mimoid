use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;

/// Compile the program and compare its output with that of GHC 9.10.3.
fn assert_matches_ghc(program: &str, expected: &str) {
    let mods = compile_program(&[SourceText::utf8("Main.hs", program)]).expect("compile_program");
    assert_e2e_without_and_with_optimization(&mods, expected);
}

#[test]
fn adr0205_i1_i2_i4_array_primitives_match_ghc() {
    assert_matches_ghc(
        include_str!("fixtures/array/primops.hs"),
        include_str!("fixtures/array/primops.txt"),
    );
}
