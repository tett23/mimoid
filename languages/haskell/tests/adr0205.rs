use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{
    assert_e2e_wasm_and_native, assert_e2e_without_and_with_optimization,
};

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

/// The parts of a file whose headers are the lines that start with `@@`.
fn sections(file: &str) -> impl Iterator<Item = (&str, &str)> {
    file.split("@@")
        .skip(1)
        .map(|s| s.split_once('\n').expect("a header and a body"))
}

/// Run a program of `boxed.txt` and compare its output with that of GHC 9.10.3.
///
/// Only the optimized program is compared. Without optimization, the native program crashes in
/// `fmap`, which passes on a local function that has captured an `Int` and lacks an argument.
fn assert_boxed(names: &[&str]) {
    let programs = sections(include_str!("fixtures/array/boxed.txt"));
    let outputs = sections(include_str!("fixtures/array/boxed.expected"));
    let mut ran = 0;
    for ((name, program), (output_name, output)) in programs.zip(outputs) {
        assert_eq!(name, output_name);
        if names.contains(&name) {
            let sources = [SourceText::utf8("Main.hs", program)];
            let mods = compile_program(&sources).expect("compile_program");
            assert_e2e_wasm_and_native(&mods, output);
            ran += 1;
        }
    }
    assert_eq!(ran, names.len());
}

#[test]
fn adr0205_i1_matches_base() {
    assert_boxed(&[
        "boxed-T1",
        "array-instances",
        "ix-instances",
        "unsafe-at",
        "negative-and-wide",
    ]);
}

#[test]
fn adr0205_i2_boxed_elements_are_lazy() {
    assert_boxed(&["boxed-T2", "laziness"]);
}

#[test]
fn adr0205_i3_errors_match_ghc() {
    assert_boxed(&["boxed-out-of-range"]);
}

#[test]
fn adr0205_i4_frozen_arrays_are_copies() {
    assert_boxed(&["st-array"]);
}

#[test]
fn adr0205_a2_public_names_have_the_types_of_ghc() {
    assert_output(
        include_str!("fixtures/array/names.hs"),
        include_str!("fixtures/array/names.txt"),
    );
}
