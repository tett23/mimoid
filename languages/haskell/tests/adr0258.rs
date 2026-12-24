//! Root ADR 0258: negative and huge lengths of `newArray#` and `newByteArray#` stop the program.
//! Do not give these lengths to GHC: its `newArray#` does not check them.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{assert_e2e_in_limited_memory, assert_e2e_runs_out_of_memory};

fn compile(main: &str) -> Vec<FrontendCoreModule> {
    let source = format!(
        r#"{{-# LANGUAGE MagicHash, UnboxedTuples #-}}
module Main where

import Data.Array (elems, listArray)
import GHC.Exts
import GHC.IO (IO (..))

array, bytes :: Int -> IO Int
array (I# n) = IO (\s -> case newArray# n () s of
  (# s1, a #) -> (# s1, I# (sizeofMutableArray# a) #))
bytes (I# n) = IO (\s -> case newByteArray# n s of
  (# s1, a #) -> case setByteArray# a 0# n 0# s1 of
    s2 -> (# s2, I# n #))

main :: IO ()
main = do
{main}"#
    );
    compile_program(&[SourceText::utf8("Main.hs", source)]).expect("compile Haskell")
}

#[test]
fn adr0258_i5_negative_and_huge_lengths() {
    let small = "  array 0 >>= print\n  bytes 3 >>= print\n  \
                 print (length (elems (listArray (0, -5) ([] :: [Int]))))\n";
    assert_e2e_in_limited_memory(&compile(small), "0\n3\n0\n");
    for call in ["array (-1)", "array (2 ^ (61 :: Int) + 4)", "bytes (-1)"] {
        let mods = compile(&format!("  putStrLn \"start\"\n  {call} >>= print\n"));
        assert_e2e_runs_out_of_memory(&mods, "start\n");
    }
}
