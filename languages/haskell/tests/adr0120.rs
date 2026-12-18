use mimoid_hs::lower::parse_module;
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

fn hs_src(name: &str, code: &str) -> SourceText {
    SourceText::utf8(name, code)
}

#[test]
fn adr0120_i1_parse_peg_runtime_internal() {
    let src = r#"{-# LANGUAGE BangPatterns #-}
{-# LANGUAGE LambdaCase #-}
{-# LANGUAGE MagicHash #-}
{-# LANGUAGE RankNTypes #-}
{-# LANGUAGE UnboxedSums #-}
{-# LANGUAGE UnboxedTuples #-}
module Peg.Runtime.Internal
  ( -- * Entry
    runParser
  , runParserRecover
  , ST (..)
  ) where

import GHC.Exts
import GHC.ST (ST (..))

-- | Haddock comment
data Result a = Ok !Int# !a | Fail !Word#

enterWindow# :: State# s -> (# State# s, (# (# Int#, Int #) | (# #) | (# Int#, Word#, Int #) #) #)
enterWindow# s =
  let !z = 0#
      !w = 0##
      !x = z +# 1# *# 2# -# 0#
  in (# s, (# (# x, 42 #) | | #) #)

useTuple :: (# Int#, Word# #) -> Int
useTuple (# a, b #) = I# a

useSum :: (# Int | Word #) -> Int
useSum = \case
  (# i | #) -> i
  (# | w #) -> 0

rankNHelper :: (forall s. ST s Int) -> Int
rankNHelper _ = 1
"#;
    parse_module(src)
        .expect("ADR 0120 I1: Haskell.hpeg must parse MagicHash/UnboxedTuples/UnboxedSums");
}

#[test]
fn adr0120_i2_ghc_exts_arrays_and_st() {
    let main_hs = hs_src(
        "Main.hs",
        r#"{-# LANGUAGE MagicHash #-}
{-# LANGUAGE UnboxedTuples #-}
module Main where

import GHC.Exts
import GHC.ST (ST (..))
import Unsafe.Coerce (unsafeCoerce)

runSTLocal :: (forall s. ST s Int) -> Int
runSTLocal (ST f) = case f realWorld# of (# _, r #) -> r

testAll :: Int
testAll = runSTLocal $ ST $ \s0 ->
  case newArray# 4# 10 s0 of
    (# s1, arr #) ->
      case writeArray# arr 1# 25 s1 of
        s2 ->
          case readArray# arr 1# s2 of
            (# s3, v1 #) ->
              case newSmallArray# 2# 7 s3 of
                (# s4, sarr #) ->
                  case writeSmallArray# sarr 0# 33 s4 of
                    s5 ->
                      case readSmallArray# sarr 0# s5 of
                        (# s6, v2 #) ->
                          case newByteArray# 8# s6 of
                            (# s7, ba #) ->
                              case setByteArray# ba 0# 8# 0# s7 of
                                s8 ->
                                  case writeWord32Array# ba 1# (wordToWord32# 0x12345678##) s8 of
                                    s9 ->
                                      case readWord32Array# ba 1# s9 of
                                        (# s10, w32 #) ->
                                          let w = word32ToWord# w32
                                              ok = eqWord# (and# w 0xffffffff##) 0x12345678##
                                              sh = uncheckedShiftL# 1## 3#
                                              !res = v1 + v2 + I# (word2Int# (or# sh (not# 0##))) + I# ok + unsafeCoerce 0
                                          in (# s10, res #)

main :: IO ()
main = print testAll
"#,
    );
    let mcore = compile_program(&[main_hs]).expect("ADR 0120 I2: GHC.Exts and GHC.ST must compile");
    // Expected: v1=25, v2=33, or# (1<<3) (not# 0) = -1, ok=1, unsafeCoerce 0 = 0 => 25 + 33 - 1 + 1 + 0 = 58
    assert_e2e_wasm_and_native(&mcore, "58\n");
}

#[test]
fn adr0120_i3_export_flag_and_pointfree_wrapper() {
    let dir = std::env::temp_dir().join(format!("mimoid_adr0120_i3_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let lib_path = dir.join("Lib.hs");
    let entry_path = dir.join("Entry.hs");
    let out_path = dir.join("out.mcor");

    std::fs::write(
        &lib_path,
        r#"module Lib (helper, applyF) where

helper :: Int -> Int
helper x = x + 1

applyF :: (Int -> Int) -> Int -> Int
applyF f x = f x
"#,
    )
    .unwrap();

    std::fs::write(
        &entry_path,
        r#"module Entry (peghs_parse_cbor_cst, otherExport) where

import Lib (helper, applyF)

peghs_parse_cbor_cst :: Int -> Int
peghs_parse_cbor_cst = applyF helper

otherExport :: Int -> Int
otherExport x = x * 2
"#,
    )
    .unwrap();

    let status = std::process::Command::new(env!("CARGO_BIN_EXE_mimoid-hs"))
        .arg(&lib_path)
        .arg(&entry_path)
        .arg("-o")
        .arg(&out_path)
        .arg("--emit")
        .arg("mcor")
        .arg("--export")
        .arg("peghs_parse_cbor_cst")
        .status()
        .expect("run mimoid-hs");
    assert!(status.success(), "mimoid-hs --export failed");

    let bytes = std::fs::read(&out_path).expect("read out.mcor");
    let module = mimoid::frontend_ir::FrontendCoreModule::from_binary_bytes(&bytes)
        .expect("decode FrontendCoreModule");
    let _ = std::fs::remove_dir_all(&dir);
    let pub_funcs: Vec<_> = module.funcs.iter().filter(|f| f.is_pub).collect();
    assert_eq!(
        pub_funcs.len(),
        1,
        "expected exactly 1 public function, got: {:?}",
        pub_funcs.iter().map(|f| &f.name).collect::<Vec<_>>()
    );
    assert_eq!(pub_funcs[0].name, "peghs_parse_cbor_cst");
    assert_eq!(pub_funcs[0].params.len(), 1);
}
