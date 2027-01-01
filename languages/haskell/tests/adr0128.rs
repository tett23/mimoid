use mimoid::frontend_ir::{FrontendCoreModule, FrontendExpr, PrimOp};
use mimoid_hs::lower::compile_source;
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn collect_primops(expr: &FrontendExpr, out: &mut Vec<PrimOp>) {
    match expr {
        FrontendExpr::Prim { op, args, .. } => {
            out.push(*op);
            for a in args {
                collect_primops(a, out);
            }
        }
        FrontendExpr::App { args, .. }
        | FrontendExpr::Jump { args, .. }
        | FrontendExpr::BuiltinCall { args, .. }
        | FrontendExpr::HostCall { args, .. }
        | FrontendExpr::Perform { args, .. } => {
            for a in args {
                collect_primops(a, out);
            }
        }
        FrontendExpr::Closure { captures, .. } => {
            for c in captures {
                collect_primops(c, out);
            }
        }
        FrontendExpr::MakeCon { fields, .. } => {
            for f in fields {
                collect_primops(f, out);
            }
        }
        FrontendExpr::Let { value, body, .. } | FrontendExpr::LetThunk { value, body, .. } => {
            collect_primops(value, out);
            collect_primops(body, out);
        }
        FrontendExpr::LetRec { bindings, body } => {
            for b in bindings {
                collect_primops(&b.value, out);
            }
            collect_primops(body, out);
        }
        FrontendExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            collect_primops(scrutinee, out);
            for a in alts {
                collect_primops(&a.body, out);
            }
            if let Some(d) = default.as_deref() {
                collect_primops(d, out);
            }
        }
        FrontendExpr::Force(inner)
        | FrontendExpr::Throw(inner)
        | FrontendExpr::Assume { body: inner, .. }
        | FrontendExpr::Resume(inner)
        | FrontendExpr::RecordGet { record: inner, .. } => collect_primops(inner, out),
        FrontendExpr::TryCatch { body, handler, .. } => {
            collect_primops(body, out);
            collect_primops(handler, out);
        }
        FrontendExpr::Handle { body, handlers, .. } => {
            collect_primops(body, out);
            for h in handlers {
                collect_primops(&h.body, out);
            }
        }
        FrontendExpr::Join { body, cont, .. } => {
            collect_primops(body, out);
            collect_primops(cont, out);
        }
        FrontendExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            collect_primops(cond, out);
            collect_primops(then_br, out);
            collect_primops(else_br, out);
        }
        FrontendExpr::CallClosure { closure, args, .. } => {
            collect_primops(closure, out);
            for a in args {
                collect_primops(a, out);
            }
        }
        FrontendExpr::While { cond, body } => {
            collect_primops(cond, out);
            collect_primops(body, out);
        }
        FrontendExpr::RecordMake { fields, .. } => {
            for (_, v) in fields {
                collect_primops(v, out);
            }
        }
        FrontendExpr::RecordSet { record, value, .. } => {
            collect_primops(record, out);
            collect_primops(value, out);
        }
        FrontendExpr::Var(_)
        | FrontendExpr::IntLit(_)
        | FrontendExpr::BoolLit(_)
        | FrontendExpr::StrLit(_)
        | FrontendExpr::HostOpaqueLit { .. }
        | FrontendExpr::BigIntLit { .. }
        | FrontendExpr::FloatLit(_)
        | FrontendExpr::UnitLit
        | FrontendExpr::MakeEffectWitness { .. }
        | FrontendExpr::Erased => {}
    }
}

fn module_primops(core: &FrontendCoreModule) -> Vec<PrimOp> {
    let mut ops = Vec::new();
    for f in &core.funcs {
        collect_primops(&f.body, &mut ops);
    }
    ops
}

#[test]
fn adr0128_i1_i2_word32_array_roundtrip_little_endian() {
    let src = r#"{-# LANGUAGE MagicHash, UnboxedTuples #-}
module Main where

import GHC.Exts

readW32 :: MutableByteArray# s -> Int# -> Int
readW32 ba i = case readWord32Array# ba i realWorld# of
  (# _, w #) -> I# (word2Int# (word32ToWord# w))

wordToLEBytes :: Int -> [Int]
wordToLEBytes w =
  let b0 = w `mod` 256
      w1 = w `div` 256
      b1 = w1 `mod` 256
      w2 = w1 `div` 256
      b2 = w2 `mod` 256
      b3 = (w2 `div` 256) `mod` 256
  in [b0, b1, b2, b3]

main :: IO ()
main = case newByteArray# 16# realWorld# of
  (# s0, ba #) ->
    case setByteArray# ba 0# 16# 0# s0 of
      s1 -> case writeWord32Array# ba 0# (wordToWord32# 0xDEADBEEF##) s1 of
        s2 -> case writeWord32Array# ba 1# (wordToWord32# 0x12345678##) s2 of
          s3 -> case writeWord32Array# ba 2# (wordToWord32# 0xFFFFFFFF##) s3 of
            s4 -> case writeWord32Array# ba 3# (wordToWord32# 0x00000000##) s4 of
              _ -> do
                print (wordToLEBytes (readW32 ba 0#))
                print [readW32 ba 0#, readW32 ba 1#, readW32 ba 2#, readW32 ba 3#]
"#;
    let core =
        compile_source(Path::new("Main.hs"), src, false).expect("compile_source should succeed");
    let expected = concat!(
        "[239,190,173,222]\n",
        "[3735928559,305419896,4294967295,0]\n",
    );
    assert_e2e_wasm_and_native(&[core], expected);
}

#[test]
fn adr0128_i3_copy_mutable_byte_array_overlap_and_zero() {
    let src = r#"{-# LANGUAGE MagicHash, UnboxedTuples #-}
module Main where

import GHC.Exts

readW32 :: MutableByteArray# s -> Int# -> Int
readW32 ba i = case readWord32Array# ba i realWorld# of
  (# _, w #) -> I# (word2Int# (word32ToWord# w))

initSeq :: MutableByteArray# s -> Int -> Int -> State# s -> State# s
initSeq ba n v s
  | v >= n = s
  | otherwise = case v of
      I# i -> case setByteArray# ba i 1# (i +# 1#) s of
        s' -> initSeq ba n (v + 1) s'

main :: IO ()
main =
  case newByteArray# 8# realWorld# of
    (# s0, baBwd #) ->
      case setByteArray# baBwd 0# 8# 0# s0 of
        s1 -> case initSeq baBwd 6 0 s1 of
          s2 -> case copyMutableByteArray# baBwd 0# baBwd 2# 4# s2 of
            s3 -> case newByteArray# 8# s3 of
              (# s4, baFwd #) ->
                case setByteArray# baFwd 0# 8# 0# s4 of
                  s5 -> case initSeq baFwd 6 0 s5 of
                    s6 -> case copyMutableByteArray# baFwd 2# baFwd 0# 4# s6 of
                      s7 -> case newByteArray# 4# s7 of
                        (# s8, baZero #) ->
                          case setByteArray# baZero 0# 4# 77# s8 of
                            s9 -> case copyMutableByteArray# baBwd 0# baZero 1# 0# s9 of
                              _ -> do
                                print [readW32 baBwd 0#, readW32 baBwd 1#]
                                print [readW32 baFwd 0#, readW32 baFwd 1#]
                                print (readW32 baZero 0#)
"#;
    let core =
        compile_source(Path::new("Main.hs"), src, false).expect("compile_source should succeed");
    let expected = concat!("[33620481,1027]\n", "[100992003,1541]\n", "1296911693\n",);
    assert_e2e_wasm_and_native(&[core], expected);
}

/// A read or a write of a word outside the array stops with an `ErrorCall` (ADR 0205). A fill that
/// leaves the array writes nothing, as `BytesFill` does. `tests/out_of_range_access_adr0021.rs`
/// checks the primops themselves.
#[test]
fn adr0128_i4_cross_backend_bytes_primops() {
    let src = r#"{-# LANGUAGE MagicHash, UnboxedTuples #-}
module Main where

import Control.Exception
import GHC.Exts
import GHC.IO (IO (..))

data Bytes = Bytes (MutableByteArray# RealWorld)

new :: Int -> IO Bytes
new (I# n) = IO (\s -> case newByteArray# n s of (# s1, ba #) -> (# s1, Bytes ba #))

fill :: Bytes -> Int -> Int -> Int -> IO ()
fill (Bytes ba) (I# off) (I# len) (I# x) = IO (\s -> case setByteArray# ba off len x s of s1 -> (# s1, () #))

readW32 :: Bytes -> Int -> IO Int
readW32 (Bytes ba) (I# i) = IO (\s -> case readWord32Array# ba i s of
  (# s1, w #) -> (# s1, I# (word2Int# (word32ToWord# w)) #))

writeW32 :: Bytes -> Int -> IO ()
writeW32 (Bytes ba) (I# i) = IO (\s -> case writeWord32Array# ba i (wordToWord32# 0x11223344##) s of
  s1 -> (# s1, () #))

try' :: Show a => IO a -> IO ()
try' x = try (x >>= evaluate) >>= either (\(ErrorCall m) -> putStrLn m) print

main :: IO ()
main = do
  ba <- new 8
  fill ba 0 8 0
  fill ba 1 3 0x1FF
  let contents = mapM (readW32 ba) [0, 1] >>= print
  contents
  mapM_ (try' . readW32 ba) [-1, 2]
  mapM_ (try' . writeW32 ba) [-1, 2]
  mapM_ (\(off, len) -> try' (fill ba off len 0x55)) [(6, 4), (-1, 2)]
  contents
  writeW32 ba 1
  contents
"#;
    let mods = compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile_program");
    let stop = "GHC.Exts: an index outside the array\n".repeat(4);
    let expected =
        format!("[4294967040,0]\n{stop}()\n()\n[4294967040,0]\n[4294967040,287454020]\n");
    assert_e2e_wasm_and_native(&mods, &expected);
}

#[test]
fn adr0128_a2_ghc_exts_single_primop_lowering() {
    let src = r#"{-# LANGUAGE MagicHash, UnboxedTuples #-}
module Main where

import GHC.Exts

testRead :: MutableByteArray# s -> Int# -> State# s -> (# State# s, Word32# #)
testRead ba i s = readWord32Array# ba i s

testWrite :: MutableByteArray# s -> Int# -> Word32# -> State# s -> State# s
testWrite ba i w s = writeWord32Array# ba i w s

testCopy :: MutableByteArray# s -> Int# -> MutableByteArray# s -> Int# -> Int# -> State# s -> State# s
testCopy src soff dst doff len s = copyMutableByteArray# src soff dst doff len s

testFill :: MutableByteArray# s -> Int# -> Int# -> Int# -> State# s -> State# s
testFill ba off len val s = setByteArray# ba off len val s

main :: IO ()
main = case newByteArray# 8# realWorld# of
  (# s0, ba #) ->
    case testFill ba 0# 8# 0# s0 of
      s1 -> case testWrite ba 0# (wordToWord32# 42##) s1 of
        s2 -> case testCopy ba 0# ba 4# 4# s2 of
          _ -> case testRead ba 1# realWorld# of
            (# _, w #) -> print (I# (word2Int# (word32ToWord# w)))
"#;
    let core =
        compile_source(Path::new("Main.hs"), src, false).expect("compile_source should succeed");

    let all_ops = module_primops(&core);
    assert!(
        all_ops.contains(&PrimOp::BytesGetU32),
        "expected PrimOp::BytesGetU32, got {all_ops:?}"
    );
    assert!(
        all_ops.contains(&PrimOp::BytesSetU32),
        "expected PrimOp::BytesSetU32, got {all_ops:?}"
    );
    assert!(
        all_ops.contains(&PrimOp::BytesCopy),
        "expected PrimOp::BytesCopy, got {all_ops:?}"
    );
    assert!(
        all_ops.contains(&PrimOp::BytesFill),
        "expected PrimOp::BytesFill, got {all_ops:?}"
    );

    for f in &core.funcs {
        if f.name.starts_with("Main.")
            || f.name.contains("readWord32Array")
            || f.name.contains("writeWord32Array")
            || f.name.contains("copyMutableByteArray")
            || f.name.contains("setByteArray")
        {
            let mut ops = Vec::new();
            collect_primops(&f.body, &mut ops);
            assert!(
                !ops.contains(&PrimOp::BytesGet) && !ops.contains(&PrimOp::BytesSet),
                "{} should not contain byte-by-byte BytesGet/BytesSet: {ops:?}",
                f.name
            );
        }
    }

    assert_e2e_wasm_and_native(&[core], "42\n");
}
