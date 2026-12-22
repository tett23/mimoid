//! Root ADR 0176: a lazy constant is not freed before the runtime reads it.

use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;

/// `mimoid-hs` prints a `Rational` as a decimal; GHC prints `1 % 2`.
#[test]
fn adr0176_i2_haskell_double_constants_print() {
    for (body, expected) in [
        ("print (toRational (0.5 :: Double))", "0.5\n"),
        ("print (1 :: Int)\n  print (id (0.5 :: Double))", "1\n0.5\n"),
        (
            "print (0.1 :: Rational)\n  print (toRational (0.5 :: Double))",
            "0.1\n0.5\n",
        ),
    ] {
        let src = format!("module Main where\n\nmain :: IO ()\nmain = do\n  {body}\n");
        let mods = compile_program(&[SourceText::utf8("Main.hs", &src)]).expect("compile Haskell");
        assert_e2e_without_and_with_optimization(&mods, expected);
    }
}
