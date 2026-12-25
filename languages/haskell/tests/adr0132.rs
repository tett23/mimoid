use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::fs;
use std::path::Path;

fn compile_hs(src: &str) -> Vec<FrontendCoreModule> {
    compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile_program")
}

#[test]
fn adr0132_i1_ghc_io_constructor_and_unio_preserve_effect_order() {
    let src = r#"
{-# LANGUAGE MagicHash #-}
{-# LANGUAGE UnboxedTuples #-}
module Main where

import Data.IORef (IORef, modifyIORef', newIORef, readIORef)
import GHC.Exts (RealWorld, State#)
import GHC.IO (IO (..), unIO)
import System.IO.Unsafe (unsafeDupablePerformIO)

stepIO :: IORef [Int] -> Int -> IO Int
stepIO ref n = do
  modifyIORef' ref (++ [n])
  pure (n * 10)

chained :: IORef [Int] -> IO Int
chained ref =
  IO (\s0 ->
    case unIO (stepIO ref 1) s0 of
      (# s1, a #) ->
        case unIO (stepIO ref 2) s1 of
          (# s2, b #) ->
            case unIO (IO (\s -> (# s, a + b #))) s2 of
              (# s3, c #) ->
                case unIO (stepIO ref 3) s3 of
                  (# s4, d #) -> (# s4, c + d #))

main :: IO ()
main = do
  let res = unsafeDupablePerformIO $ do
        ref <- newIORef ([] :: [Int])
        total <- chained ref
        logEntries <- readIORef ref
        pure (total, logEntries)
  print res
"#;
    let mods = compile_hs(src);
    assert_e2e_wasm_and_native(&mods, "(60,[1,2,3])\n");
}

#[test]
fn adr0132_i2_addr_and_bytearray_primitives_match_cbor_encoding() {
    let src = r###"
{-# LANGUAGE MagicHash #-}
{-# LANGUAGE OverloadedStrings #-}
{-# LANGUAGE UnboxedTuples #-}
module Main where

import Data.Array.Byte (ByteArray (..))
import qualified Data.ByteString as BS
import qualified Data.ByteString.Internal as BSI
import qualified Data.ByteString.Unsafe as BSU
import Data.Text (Text)
import qualified Data.Text as T
import qualified Data.Text.Foreign as TF
import qualified GHC.IsList as L
import Data.Text.Internal (Text (..))
import Data.Word (Word8)
import Foreign.Marshal.Alloc (allocaBytes, free, mallocBytes, reallocBytes)
import Foreign.Ptr (Ptr (..), castPtr, plusPtr)
import Foreign.Storable (peekByteOff, pokeByteOff)
import GHC.Exts
  ( Addr#
  , Int (..)
  , Int#
  , Ptr (..)
  , RealWorld
  , State#
  , Word#
  , copyAddrToAddrNonOverlapping#
  , copyByteArrayToAddr#
  , indexWord8Array#
  , int2Word#
  , isTrue#
  , keepAlive#
  , ltWord#
  , minusAddr#
  , or#
  , plusAddr#
  , readAddrOffAddr#
  , readIntOffAddr#
  , uncheckedShiftL#
  , uncheckedShiftRL#
  , word2Int#
  , word8ToWord#
  , wordToWord8#
  , writeIntOffAddr#
  , writeWord8OffAddr#
  , (+#)
  , (<#)
  , (<=#)
  , (==#)
  , (>=#)
  )
import GHC.ForeignPtr (ForeignPtr (..))
import GHC.IO (IO (..), unIO)

pokeHead# :: Word# -> Word# -> Addr# -> State# RealWorld -> (# State# RealWorld, Addr# #)
pokeHead# major# n# p# s0
  | isTrue# (n# `ltWord#` 24##) =
      (# writeWord8OffAddr# p# 0# (wordToWord8# (tag# `or#` n#)) s0, plusAddr# p# 1# #)
  | isTrue# (n# `ltWord#` 0x100##) =
      let s1 = writeWord8OffAddr# p# 0# (wordToWord8# (tag# `or#` 24##)) s0
          s2 = writeWord8OffAddr# p# 1# (wordToWord8# n#) s1
       in (# s2, plusAddr# p# 2# #)
  | isTrue# (n# `ltWord#` 0x10000##) =
      let s1 = writeWord8OffAddr# p# 0# (wordToWord8# (tag# `or#` 25##)) s0
          s2 = writeWord8OffAddr# p# 1# (wordToWord8# (n# `uncheckedShiftRL#` 8#)) s1
          s3 = writeWord8OffAddr# p# 2# (wordToWord8# n#) s2
       in (# s3, plusAddr# p# 3# #)
  | otherwise =
      let s1 = writeWord8OffAddr# p# 0# (wordToWord8# (tag# `or#` 26##)) s0
          s2 = writeWord8OffAddr# p# 1# (wordToWord8# (n# `uncheckedShiftRL#` 24#)) s1
          s3 = writeWord8OffAddr# p# 2# (wordToWord8# (n# `uncheckedShiftRL#` 16#)) s2
          s4 = writeWord8OffAddr# p# 3# (wordToWord8# (n# `uncheckedShiftRL#` 8#)) s3
          s5 = writeWord8OffAddr# p# 4# (wordToWord8# n#) s4
       in (# s5, plusAddr# p# 5# #)
  where
    tag# = major# `uncheckedShiftL#` 5#

pokeTextPrim# :: Text -> Addr# -> State# RealWorld -> (# State# RealWorld, Addr# #)
pokeTextPrim# (Text (ByteArray ba#) (I# off#) (I# len#)) dst0# s0 =
  case pokeHead# 3## (int2Word# len#) dst0# s0 of
    (# s1, dst1# #) ->
      let s2 = copyByteArrayToAddr# ba# off# dst1# len# s1
       in (# s2, plusAddr# dst1# len# #)

pokeBSPrim# :: BS.ByteString -> Addr# -> State# RealWorld -> (# State# RealWorld, Addr# #)
pokeBSPrim# (BSI.BS (ForeignPtr addr# fpc) (I# len#)) dst# s0 =
  keepAlive# fpc s0 (\s1 -> (# copyAddrToAddrNonOverlapping# addr# dst# len# s1, plusAddr# dst# len# #))

encodeSample :: Text -> BS.ByteString -> IO BS.ByteString
encodeSample txt bs =
  allocaBytes 24 $ \statePtr@(Ptr statePtr#) -> do
    base0 <- mallocBytes 128 :: IO (Ptr Word8)
    pokeByteOff statePtr 0 base0
    pokeByteOff statePtr 8 (0 :: Int)
    pokeByteOff statePtr 16 (128 :: Int)
    base1 <- reallocBytes base0 256 :: IO (Ptr Word8)
    pokeByteOff statePtr 0 base1
    pokeByteOff statePtr 16 (256 :: Int)
    IO (\s0 ->
      case readAddrOffAddr# statePtr# 0# s0 of
        (# s1, b# #) ->
          case readIntOffAddr# statePtr# 1# s1 of
            (# s2, len0# #) ->
              let p0# = plusAddr# b# len0#
               in case pokeTextPrim# txt p0# s2 of
                    (# s3, p1# #) ->
                      case pokeBSPrim# bs p1# s3 of
                        (# s4, p2# #) ->
                          case copyAddrToAddrNonOverlapping# "\100ok"# p2# 3# s4 of
                            s5 ->
                              let !p3# = plusAddr# p2# 3#
                                  !s6 = writeIntOffAddr# statePtr# 1# (minusAddr# p3# b#) s5
                               in (# s6, () #))
    finalLen <- peekByteOff statePtr 8 :: IO Int
    baseFinal <- peekByteOff statePtr 0 :: IO (Ptr Word8)
    baseTrimmed <- reallocBytes baseFinal finalLen
    BSU.unsafePackMallocCStringLen (castPtr baseTrimmed, finalLen)

main :: IO ()
main = do
  let ba = L.fromList [65, 66, 67]
  let ByteArray ba# = ba
  let b0 = case ba# of x -> word2Int# (word8ToWord# (indexWord8Array# x 0#))
  print (I# b0)
  print (TF.lengthWord8 (T.pack "あ"))

  let t0 = T.pack ""
  let t1 = T.pack "a"
  let t23 = T.pack (replicate 23 'x')
  let t24 = T.pack (replicate 24 'y')
  let t255 = T.pack (replicate 255 'z')
  let t256 = T.pack (replicate 256 'w')
  let tUtf8 = T.pack "あ"

  r0 <- encodeSample t0 (BS.pack [0x01])
  r1 <- encodeSample t1 (BS.pack [0x02])
  r23 <- encodeSample t23 BS.empty
  r24 <- encodeSample t24 BS.empty
  r255 <- encodeSample t255 BS.empty
  r256 <- encodeSample t256 BS.empty
  rUtf8 <- encodeSample tUtf8 BS.empty

  print (BS.unpack r0)
  print (BS.unpack r1)
  print (BS.length r23, BS.take 2 r23)
  print (BS.length r24, BS.unpack (BS.take 2 r24))
  print (BS.length r255, BS.unpack (BS.take 2 r255))
  print (BS.length r256, BS.unpack (BS.take 3 r256))
  print (BS.unpack rUtf8)

  -- Verify 65536 boundary header via direct primitive
  allocaBytes 16 $ \(Ptr p#) -> do
    IO (\s0 ->
      case pokeHead# 3## 65535## p# s0 of
        (# s1, p1# #) ->
          case pokeHead# 3## 65536## p1# s1 of
            (# s2, _ #) -> (# s2, () #))
    bsH <- BSU.unsafePackMallocCStringLen (Ptr p#, 8)
    print (BS.unpack bsH)
"###;
    let mods = compile_hs(src);
    assert_e2e_wasm_and_native(
        &mods,
        "65\n3\n[96,1,100,111,107]\n[97,97,2,100,111,107]\n(27,\"wx\")\n(29,[120,24])\n(260,[120,255])\n(262,[121,1,0])\n[99,227,129,130,100,111,107]\n[121,255,255,122,0,1,0,0]\n",
    );
}

#[test]
fn adr0132_i3_cbor_direct_matches_legacy_cbor_bytes() {
    let peg_runtime_src = Path::new(
        "/Users/tett23/repositories/src/github.com/tett23/peg-hs/packages/peg-runtime/src",
    );
    if !peg_runtime_src.is_dir() {
        return;
    }

    let load_peg = |rel: &str, mod_name: &str| {
        let p = peg_runtime_src.join(rel);
        let content = fs::read_to_string(&p).expect("read peg-runtime source");
        SourceText::utf8(mod_name, &content)
    };

    let main_src = r#"
{-# LANGUAGE OverloadedStrings #-}
module Main where

import qualified Data.ByteString as BS
import qualified Data.Set as S
import Data.Text (Text)
import qualified Data.Text as T
import qualified Peg.Runtime.Cbor as LegacyCbor
import qualified Peg.Runtime.Cbor.Direct as DirectCbor
import Peg.Runtime.Internal (Expected (..), Pos (..), SyntaxError (..))
import Peg.Runtime.Json (Json (..), parseResultJson)
import Peg.Runtime.Syntax
  ( Child (..)
  , SyntaxKind (..)
  , SyntaxNode
  , errorKind
  , syntaxRoot
  )

kindName :: SyntaxKind -> Text
kindName (SyntaxKind 0) = "root"
kindName (SyntaxKind 1) = "expr"
kindName (SyntaxKind 2) = "ident"
kindName k | k == errorKind = "error"
kindName (SyntaxKind n) = T.pack ("k" ++ show n)

checkCase :: String -> SyntaxNode -> [SyntaxError] -> Maybe Json -> IO ()
checkCase label root errs ast = do
  let legacy = LegacyCbor.renderCbor (parseResultJson kindName root errs ast)
  let direct = DirectCbor.renderParseResultCbor kindName root errs ast
  putStrLn (label ++ ":" ++ show (legacy == direct))

main :: IO ()
main = do
  let emptyRoot = syntaxRoot "" (SyntaxKind 0) []
  checkCase "empty" emptyRoot [] Nothing

  let okInput = "hello\n世界"
  let okKids =
        [ CNode (SyntaxKind 1) 0 12
            [ CToken (SyntaxKind 2) 0 6 (Just "head")
            , CToken (SyntaxKind 2) 6 12 Nothing
            ]
            (Just "body")
        ]
  let okRoot = syntaxRoot okInput (SyntaxKind 0) okKids
  let astVal = Just (JObject [("ok", JBool True), ("count", JNumber (-42)), ("items", JArray [JNull, JString "x"])])
  checkCase "ok" okRoot [] astVal

  let err1 = SyntaxError
        { syntaxErrorRange = (0, 5)
        , syntaxErrorPos = Pos 0 1 1
        , syntaxErrorLabel = Just "expr"
        , syntaxErrorMessage = Just "unexpected token"
        , syntaxErrorExpected = S.fromList [ExpectedName "ident", ExpectedLiteral "let", ExpectedClass "[a-z]", ExpectedAny, ExpectedEnd]
        }
  let errRoot = syntaxRoot "hello" errorKind [CToken (SyntaxKind 2) 0 5 Nothing]
  checkCase "err" errRoot [err1] astVal
"#;

    let sources = vec![
        SourceText::utf8("Main.hs", main_src),
        load_peg("Peg/Runtime/Position.hs", "Peg/Runtime/Position.hs"),
        load_peg("Peg/Runtime/Internal.hs", "Peg/Runtime/Internal.hs"),
        load_peg("Peg/Runtime/Json.hs", "Peg/Runtime/Json.hs"),
        load_peg("Peg/Runtime/Syntax.hs", "Peg/Runtime/Syntax.hs"),
        load_peg("Peg/Runtime/Cbor.hs", "Peg/Runtime/Cbor.hs"),
        load_peg("Peg/Runtime/Cbor/Direct.hs", "Peg/Runtime/Cbor/Direct.hs"),
    ];

    let mods = compile_program(&sources).expect("compile_program with Peg.Runtime.Cbor.Direct");
    assert_e2e_wasm_and_native(&mods, "empty:True\nok:True\nerr:True\n");
}
