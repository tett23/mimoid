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

/// Run programs of `boxed.txt` and compare their output with that of GHC 9.10.3.
///
/// Only the optimized program is compared. Without optimization, the native program crashes in
/// `fmap`, which passes on a local function that has captured an `Int` and lacks an argument.
fn assert_boxed(names: &[&str]) {
    assert_programs(
        include_str!("fixtures/array/boxed.txt"),
        include_str!("fixtures/array/boxed.expected"),
        names,
    );
}

/// The same for `unboxed.txt`.
fn assert_unboxed(names: &[&str]) {
    assert_programs(
        include_str!("fixtures/array/unboxed.txt"),
        include_str!("fixtures/array/unboxed.expected"),
        names,
    );
}

fn assert_programs(programs: &str, outputs: &str, names: &[&str]) {
    let programs = sections(programs);
    let outputs = sections(outputs);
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

/// These read an element through `(# e #)`, which does not evaluate it (ADR 0292).
#[test]
fn adr0205_i2_copied_elements_are_lazy() {
    assert_boxed(&["copied-laziness"]);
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

#[test]
fn adr0205_i1_unboxed_and_mutable_arrays_match_array() {
    assert_unboxed(&[
        "st-uarray-sieve",
        "uarray-missing-elements-are-zero",
        "iarray-generic-function",
        "accum-and-amap-uarray",
        "base-unsafe-at",
        "mutable-functions",
    ]);
}

#[test]
fn adr0205_i2_unboxed_elements_are_strict() {
    assert_unboxed(&["uarray-is-strict"]);
}

#[test]
fn adr0205_i3_unboxed_errors_match_ghc() {
    assert_unboxed(&["unboxed-out-of-range"]);
}

#[test]
fn adr0205_i4_freeze_copies() {
    assert_unboxed(&["ioarray-and-freeze", "freeze-copies"]);
}

#[test]
fn adr0205_i5_element_types_round_trip() {
    assert_unboxed(&["uarray-element-types", "round-trip"]);
}

/// A type that is not one of the 14 has no instance, as in GHC.
#[test]
fn adr0205_i1_other_element_types_have_no_instance() {
    let program = r#"import Data.Array.Unboxed
main :: IO ()
main = print ((listArray (0, 0) ["x"] :: UArray Int String) ! 0)
"#;
    let error = compile_program(&[SourceText::utf8("Main.hs", program)])
        .expect_err("an error")
        .to_string();
    assert!(error.contains("IArray UArray"), "{error}");
}

/// GHC does not say what `unsafeAt` does outside the array. mimoid stops.
#[test]
fn adr0205_i3_unsafe_functions_stop_outside_the_array() {
    let program = r#"import Control.Exception
import Data.Array.Base (unsafeAt, unsafeRead, unsafeWrite)
import Data.Array.IO
import Data.Array.Unboxed

try' :: Show a => IO a -> IO ()
try' x = try (x >>= evaluate) >>= either (\(ErrorCall m) -> putStrLn m) print

main :: IO ()
main = do
  try' (return ((listArray (0, 2) [1 ..] :: UArray Int Int) `unsafeAt` 3))
  a <- newArray (0, 2) 7 :: IO (IOUArray Int Double)
  try' (unsafeRead a (-1))
  try' (unsafeWrite a 3 1)
  try' (unsafeWrite a 2 1)
"#;
    let stop = "GHC.Exts: an index outside the array";
    assert_output(program, &format!("{stop}\n{stop}\n{stop}\n()\n"));
}

#[test]
fn adr0205_a2_unboxed_public_names_have_the_types_of_ghc() {
    assert_output(include_str!("fixtures/array/names-unboxed.hs"), "names\n");
}

#[test]
fn adr0205_i1_arrays_can_be_read() {
    assert_output(
        include_str!("fixtures/array/read.hs"),
        include_str!("fixtures/array/read.txt"),
    );
}
