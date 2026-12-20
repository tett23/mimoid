use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, assert_e2e_wasm_and_native_traps};

fn compile_hs(src: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&[SourceText::utf8("Main.hs", src)])
}

#[test]
fn adr0157_i3_i4_a2_a3_strict_text_and_seq_loops() {
    let src = r#"{-# LANGUAGE OverloadedStrings #-}
module Main where

import qualified Data.Text as T

strictLen :: Int -> [a] -> Int
strictLen acc [] = acc
strictLen acc (_:xs) =
  let acc' = acc + 1
  in seq acc' (strictLen acc' xs)

main :: IO ()
main = do
  let sep = "," :: T.Text
  let emptyTs = [] :: [T.Text]
  let oneTs = ["line"] :: [T.Text]
  let manyTs = replicate 20000 ("line" :: T.Text)
  let manyInts = replicate 20000 (1 :: Int)
  print (T.length (T.concat emptyTs))
  print (T.length (T.unlines emptyTs))
  print (T.length (T.intercalate sep emptyTs))
  print (length ([] :: [Int]))
  print (T.concat oneTs == "line")
  print (T.unlines oneTs == "line\n")
  print (T.intercalate sep oneTs == "line")
  print (T.length (T.concat manyTs))
  print (T.length (T.unlines manyTs))
  print (T.length (T.intercalate sep manyTs))
  print (length manyInts)
  print (strictLen 0 manyInts)
"#;
    let mods = compile_hs(src).expect("compile strict text and seq loops");
    let expected = "\
0\n\
0\n\
0\n\
0\n\
True\n\
True\n\
True\n\
80000\n\
100000\n\
99999\n\
20000\n\
20000\n";
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0157_i4_seq_preserves_eval_order_and_bottom() {
    // First argument is bottom: must trap.
    let trap_src = r#"module Main where

main :: IO ()
main = print (seq (error "boom" :: Int) (42 :: Int))
"#;
    let trap_mods = compile_hs(trap_src).expect("compile seq bottom first arg");
    assert_e2e_wasm_and_native_traps(&trap_mods, "");

    // Second argument is bottom but never forced: must succeed and return first arg of const.
    let lazy_src = r#"module Main where

main :: IO ()
main = print (const (7 :: Int) (seq (1 :: Int) (error "unforced" :: Int)))
"#;
    let lazy_mods = compile_hs(lazy_src).expect("compile seq lazy second arg");
    assert_e2e_wasm_and_native(&lazy_mods, "7\n");

    // Shadowed user-defined seq must NOT be lowered as Prelude.seq.
    let shadow_src = r#"module Main where

seq :: a -> b -> b
seq _ b = b

main :: IO ()
main = print (seq (error "ignored" :: Int) (99 :: Int))
"#;
    let shadow_mods = compile_hs(shadow_src).expect("compile shadowed seq");
    assert_e2e_wasm_and_native(&shadow_mods, "99\n");
}
