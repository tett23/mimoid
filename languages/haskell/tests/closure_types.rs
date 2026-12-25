//! The types inferred for the parameters of a closure match the values it gets, with and
//! without optimisation.

use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;

/// `go` captures the argument `n`, and gets a lazy value as its first argument.
#[test]
fn a_captured_integer_is_not_a_pointer() {
    let src = r#"module Main where
fil :: Int -> (Int -> Int) -> Int -> Int
fil i next = \s -> next s
main :: IO ()
main = print (am 2 7)
am :: Int -> Int -> Int
am n x = let go i s | i == n = s
                    | otherwise = fil i (go (i + 1)) s
    in go 0 x
"#;
    let mods = compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile Haskell");
    assert_e2e_without_and_with_optimization(&mods, "7\n");
}
