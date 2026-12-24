use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;

fn assert_output(program: &str, expected: &str) {
    let mods = compile_program(&[SourceText::utf8("Main.hs", program)]).expect("compile_program");
    assert_e2e_without_and_with_optimization(&mods, expected);
}

/// The expected output is that of GHC 9.10.3.
#[test]
fn adr0205_i1_i2_i4_array_primitives_match_ghc() {
    assert_output(
        include_str!("fixtures/array/primops.hs"),
        include_str!("fixtures/array/primops.txt"),
    );
}

/// GHC does not say what happens outside the array. mimoid stops.
#[test]
fn adr0205_i3_array_primitives_stop_outside_the_array() {
    let program = r#"{-# LANGUAGE MagicHash, UnboxedTuples #-}
module Main where
import Control.Exception
import GHC.Exts

data Arr = Arr (Array# Int)

arr :: Arr
arr = case newArray# 3# 7 realWorld# of
  (# s, m #) -> case unsafeFreezeArray# m s of (# _, a #) -> Arr a

index, clone :: Arr -> Int -> Int -> Int
index (Arr a) (I# i) _ = case indexArray# a i of (# x #) -> x
clone (Arr a) (I# i) (I# n) = I# (sizeofArray# (cloneArray# a i n))

try' :: Int -> IO ()
try' x = do
  r <- try (evaluate x)
  putStrLn (either (\(ErrorCall m) -> m) show r)

main :: IO ()
main = do
  mapM_ (\i -> try' (index arr i 0)) [2, 3, -1]
  mapM_ (\(i, n) -> try' (clone arr i n)) [(1, 2), (3, 0), (1, 3), (0, -1), (-1, 1), (4, 0)]
"#;
    let index = "GHC.Exts: an index outside the array";
    let copy = "GHC.Exts: a copy outside the array";
    let expected = ["7", index, index, "2", "0", copy, copy, copy, copy].join("\n") + "\n";
    assert_output(program, &expected);
}
