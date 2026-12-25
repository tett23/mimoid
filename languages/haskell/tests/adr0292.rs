use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{
    assert_e2e_without_and_with_optimization, outputs_wasm_and_native,
};

/// The expected output is that of GHC 9.10.3.
#[test]
fn adr0292_i1_i2_i3_a1_single_results_match_ghc() {
    let program = include_str!("fixtures/lazy-single/main.hs");
    let mods = compile_program(&[SourceText::utf8("Main.hs", program)]).expect("compile_program");
    assert_e2e_without_and_with_optimization(&mods, include_str!("fixtures/lazy-single/main.txt"));
}

/// The result of `apply` is a thunk that both uses share.
#[test]
fn adr0292_i4_a_result_is_evaluated_once() {
    let program = r#"{-# LANGUAGE MagicHash, UnboxedTuples #-}
module Main where
import Debug.Trace (trace)
import GHC.Exts

apply :: (a -> b) -> a -> State# s -> (# State# s, b #)
apply f x s = (# s, f x #)
{-# NOINLINE apply #-}

main :: IO ()
main = case apply (\k -> trace "once" (k + 1)) (2 :: Int) realWorld# of
  (# _, x #) -> print (x + x)
"#;
    let mods = compile_program(&[SourceText::utf8("Main.hs", program)]).expect("compile_program");
    for run in outputs_wasm_and_native(&mods) {
        assert!(run.status.success(), "{run:?}");
        assert_eq!(String::from_utf8_lossy(&run.stdout), "6\n");
        let traced = String::from_utf8_lossy(&run.stderr).matches("once").count();
        assert_eq!(traced, 1, "{run:?}");
    }
}
