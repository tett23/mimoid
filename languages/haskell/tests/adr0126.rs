use mimoid::frontend_ir::{FrontendCoreModule, FrontendExpr, FrontendFunc};
use mimoid_hs::lower::compile_source;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn expr_calls_any(expr: &FrontendExpr, substrs: &[&str]) -> bool {
    match expr {
        FrontendExpr::App { func, args, .. } => {
            substrs.iter().any(|s| func.contains(s))
                || args.iter().any(|a| expr_calls_any(a, substrs))
        }
        FrontendExpr::Closure { func, captures } => {
            substrs.iter().any(|s| func.contains(s))
                || captures.iter().any(|c| expr_calls_any(c, substrs))
        }
        FrontendExpr::Prim { args, .. } => args.iter().any(|a| expr_calls_any(a, substrs)),
        FrontendExpr::MakeCon { fields, .. } => fields.iter().any(|a| expr_calls_any(a, substrs)),
        FrontendExpr::Let { value, body, .. } | FrontendExpr::LetThunk { value, body, .. } => {
            expr_calls_any(value, substrs) || expr_calls_any(body, substrs)
        }
        FrontendExpr::LetRec { bindings, body } => {
            bindings.iter().any(|b| expr_calls_any(&b.value, substrs))
                || expr_calls_any(body, substrs)
        }
        FrontendExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            expr_calls_any(scrutinee, substrs)
                || alts.iter().any(|a| expr_calls_any(&a.body, substrs))
                || default
                    .as_deref()
                    .is_some_and(|d| expr_calls_any(d, substrs))
        }
        FrontendExpr::Force(inner)
        | FrontendExpr::Throw(inner)
        | FrontendExpr::Assume { body: inner, .. } => expr_calls_any(inner, substrs),
        FrontendExpr::TryCatch { body, handler, .. } => {
            expr_calls_any(body, substrs) || expr_calls_any(handler, substrs)
        }
        FrontendExpr::HostCall { args, .. } | FrontendExpr::Perform { args, .. } => {
            args.iter().any(|a| expr_calls_any(a, substrs))
        }
        FrontendExpr::Handle { body, handlers, .. } => {
            expr_calls_any(body, substrs)
                || handlers.iter().any(|h| expr_calls_any(&h.body, substrs))
        }
        FrontendExpr::Resume(inner) => expr_calls_any(inner, substrs),
        FrontendExpr::Join { body, cont, .. } => {
            expr_calls_any(body, substrs) || expr_calls_any(cont, substrs)
        }
        FrontendExpr::Jump { args, .. } | FrontendExpr::BuiltinCall { args, .. } => {
            args.iter().any(|a| expr_calls_any(a, substrs))
        }
        FrontendExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            expr_calls_any(cond, substrs)
                || expr_calls_any(then_br, substrs)
                || expr_calls_any(else_br, substrs)
        }
        FrontendExpr::CallClosure { closure, args, .. } => {
            expr_calls_any(closure, substrs) || args.iter().any(|a| expr_calls_any(a, substrs))
        }
        FrontendExpr::While { cond, body } => {
            expr_calls_any(cond, substrs) || expr_calls_any(body, substrs)
        }
        FrontendExpr::RecordMake { fields, .. } => {
            fields.iter().any(|(_, v)| expr_calls_any(v, substrs))
        }
        FrontendExpr::RecordGet { record, .. } => expr_calls_any(record, substrs),
        FrontendExpr::RecordSet { record, value, .. } => {
            expr_calls_any(record, substrs) || expr_calls_any(value, substrs)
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
        | FrontendExpr::Erased => false,
    }
}

fn find_func<'a>(core: &'a FrontendCoreModule, name: &str) -> &'a FrontendFunc {
    core.funcs
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("missing function {name}"))
}

#[test]
fn adr0126_i1_i4_static_text_literal_utf8() {
    let src = r#"{-# LANGUAGE OverloadedStrings #-}
module Main where

import qualified Data.ByteString.Internal as BI
import qualified Data.Text as T
import qualified Data.Text.Encoding as TE

tEmpty :: T.Text
tEmpty = ""

tAscii :: T.Text
tAscii = "type"

tAsciiAgain :: T.Text
tAsciiAgain = T.pack "type"

tUnicode :: T.Text
tUnicode = "日本語🚀"

tEmoji :: T.Text
tEmoji = "あいう😀"

main :: IO ()
main = do
  print (BI.toBytes (TE.encodeUtf8 tEmpty))
  print (BI.toBytes (TE.encodeUtf8 tAscii))
  print (BI.toBytes (TE.encodeUtf8 tAsciiAgain))
  print (BI.toBytes (TE.encodeUtf8 tUnicode))
  print (BI.toBytes (TE.encodeUtf8 tEmoji))
"#;
    let core =
        compile_source(Path::new("Main.hs"), src, false).expect("compile_source should succeed");

    // I4: None of the Main module functions or text_lit helpers call encodeChar or Data.Text.pack
    for name in [
        "Main__tEmpty",
        "Main__tAscii",
        "Main__tAsciiAgain",
        "Main__tUnicode",
        "Main__tEmoji",
        "Main__main",
    ] {
        let f = find_func(&core, name);
        assert!(
            !expr_calls_any(
                &f.body,
                &["encodeChar", "Data__Text__Internal__pack", "fromBytes"]
            ),
            "unexpected dynamic Text construction in {}: {:?}",
            f.name,
            f.body
        );
    }

    // I4: "type" used via OverloadedStrings and T.pack is shared as a single static text_lit
    let text_lit_count = core
        .funcs
        .iter()
        .filter(|f| f.name.starts_with("Main__1text"))
        .count();
    assert_eq!(
        text_lit_count, 4,
        "expected 4 unique static text literals (\"\", \"type\", \"日本語🚀\", \"あいう😀\"), got {text_lit_count}"
    );
    for f in core
        .funcs
        .iter()
        .filter(|f| f.name.starts_with("Main__1text"))
    {
        assert!(
            !expr_calls_any(
                &f.body,
                &["encodeChar", "Data__Text__Internal__pack", "fromBytes"]
            ),
            "unexpected dynamic Text construction in {}: {:?}",
            f.name,
            f.body
        );
    }
    let t_ascii = find_func(&core, "Main__tAscii");
    let t_ascii_again = find_func(&core, "Main__tAsciiAgain");
    assert_eq!(t_ascii.body, t_ascii_again.body);

    let expected = concat!(
        "[]\n",
        "[116,121,112,101]\n",
        "[116,121,112,101]\n",
        "[230,151,165,230,156,172,232,170,158,240,159,154,128]\n",
        "[227,129,130,227,129,132,227,129,134,240,159,152,128]\n",
    );
    assert_e2e_wasm_and_native(&[core], expected);
}

#[test]
fn adr0126_i2_copy_bytes_boundaries() {
    let src = r#"module Main where

import qualified Data.ByteString.Internal as BI
import Data.Word (Word8)
import Foreign.Marshal.Utils (copyBytes)
import Foreign.Ptr (Ptr (..), plusPtr)
import GHC.ForeignPtr (ForeignPtr (..))

-- Copies `n` bytes of `src` from `from` to `at`.
copy :: Ptr Word8 -> Int -> BI.ByteString -> Int -> Int -> IO ()
copy d at (BI.BS (ForeignPtr p _) _) from n = copyBytes (d `plusPtr` at) (Ptr p `plusPtr` from) n

main :: IO ()
main = do
  let src = BI.fromBytes [10, 20, 30, 40, 50]
      dstZero = BI.unsafeCreate 5 (\d -> do
        copy d 0 (BI.fromBytes [1, 2, 3, 4, 5]) 0 5
        copy d 2 src 1 0)
      dstFull = BI.unsafeCreate (BI.length src) (\d -> copy d 0 src 0 (BI.length src))
      dstSlice = BI.unsafeCreate 6 (\d -> do
        copy d 0 (BI.fromBytes [9, 9, 9, 9, 9, 9]) 0 6
        copy d 1 src 2 3)
      dstFwdOverlap = BI.unsafeCreate 6 (\d -> do
        copy d 0 (BI.fromBytes [1, 2, 3, 4, 5, 6]) 0 6
        copyBytes d (d `plusPtr` 2) 4)
      dstBwdOverlap = BI.unsafeCreate 6 (\d -> do
        copy d 0 (BI.fromBytes [1, 2, 3, 4, 5, 6]) 0 6
        copyBytes (d `plusPtr` 2) d 4)
  print (BI.toBytes dstZero)
  print (BI.toBytes dstFull)
  print (BI.toBytes dstSlice)
  print (BI.toBytes dstFwdOverlap)
  print (BI.toBytes dstBwdOverlap)
"#;
    let core =
        compile_source(Path::new("Main.hs"), src, false).expect("compile_source should succeed");
    let expected = concat!(
        "[1,2,3,4,5]\n",
        "[10,20,30,40,50]\n",
        "[9,30,40,50,9,9]\n",
        "[3,4,5,6,5,6]\n",
        "[1,2,1,2,3,4]\n",
    );
    assert_e2e_wasm_and_native(&[core], expected);
}

#[test]
fn adr0126_i3_builder_cbor_primitives() {
    let src = r#"{-# LANGUAGE OverloadedStrings #-}
module Main where

import qualified Data.ByteString.Builder as B
import qualified Data.ByteString.Internal as BI
import qualified Data.ByteString.Lazy as L
import Data.Text ()
import qualified Data.Text.Encoding as TE
import Data.List (foldl')

main :: IO ()
main = do
  let b1 = B.word32BE 0x01020304 <> B.byteString (TE.encodeUtf8 "ab")
      b2 = B.word8 0xAA
        <> B.word16BE 0x1234
        <> B.word32BE 0x89ABCDEF
        <> B.word64BE 0x0102030405060708
        <> B.byteString (BI.fromBytes [])
        <> mempty
      -- Deep left-nested and right-nested trees that also exceed initial 256-byte capacity
      deepLeft = foldl' (\acc i -> acc <> B.word32BE (0x10000000 + i)) mempty [0..99]
      deepRight = foldr (\i acc -> B.word16BE (0x2000 + i) <> acc) mempty [0..199]
      bsLeft = L.toStrict (B.toLazyByteString deepLeft)
      bsRight = L.toStrict (B.toLazyByteString deepRight)
  print (BI.toBytes (L.toStrict (B.toLazyByteString b1)))
  print (BI.toBytes (L.toStrict (B.toLazyByteString b2)))
  print [BI.length bsLeft, BI.unsafeIndex bsLeft 0, BI.unsafeIndex bsLeft 3, BI.unsafeIndex bsLeft 399]
  print [BI.length bsRight, BI.unsafeIndex bsRight 0, BI.unsafeIndex bsRight 1, BI.unsafeIndex bsRight 399]
"#;
    let core =
        compile_source(Path::new("Main.hs"), src, false).expect("compile_source should succeed");
    let expected = concat!(
        "[1,2,3,4,97,98]\n",
        "[170,18,52,137,171,205,239,1,2,3,4,5,6,7,8]\n",
        "[400,16,0,99]\n",
        "[400,32,0,199]\n",
    );
    assert_e2e_wasm_and_native(&[core], expected);
}
