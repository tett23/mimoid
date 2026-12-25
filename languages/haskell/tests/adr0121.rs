use mimoid_hs::lower::compile_source;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_lang_common::ir::unescape_string;
use std::path::Path;

#[test]
fn adr0121_i1_unicode_decimal_escapes_in_unescape_and_haskell() {
    assert_eq!(unescape_string(r"\969"), "\u{03c9}");
    assert_eq!(unescape_string(r"\2331"), "\u{e9}1");

    let src = r#"module Main where
import Data.Char (ord)

main :: IO ()
main = do
  let s = "\969"
  print (ord (head s))
"#;
    let core =
        compile_source(Path::new("Main.hs"), src, false).expect("compile_source should succeed");
    assert_e2e_wasm_and_native(&[core], "969\n");
}

#[test]
fn adr0121_i2_builder_to_lazy_bytestring_100k_chunks_no_stack_overflow() {
    let src = r#"module Main where
import qualified Data.ByteString.Builder as B
import qualified Data.ByteString.Lazy as L
import qualified Data.ByteString as BS
import qualified Data.ByteString.Unsafe as BU
import Data.List (foldl')
import Data.Word (Word8)

main :: IO ()
main = do
  let builder = foldl' (\acc k -> acc <> B.word8 (fromIntegral (k `mod` 251))) mempty [1..100000]
                  <> B.byteString (BS.pack [1, 2, 3, 4])
      lbs = B.toLazyByteString builder
      bs = L.toStrict lbs
      len = BS.length bs
      firstByte = fromIntegral (BU.unsafeIndex bs 0)
      lastByte = fromIntegral (BU.unsafeIndex bs (len - 1))
  print (len + firstByte + lastByte)
"#;
    let core =
        compile_source(Path::new("Main.hs"), src, false).expect("compile_source should succeed");
    // 100000 + 4 = 100004 bytes; firstByte = 1 % 251 = 1, lastByte = 4 (from [1,2,3,4])
    // 100004 + 1 + 4 = 100009
    let handle = std::thread::Builder::new()
        .name("adr0121-2mib-stack".to_owned())
        .stack_size(2 * 1024 * 1024)
        .spawn(move || {
            assert_e2e_wasm_and_native(&[core], "100009\n");
        })
        .expect("spawn 2 MiB stack test thread");
    handle
        .join()
        .expect("2 MiB stack thread should not overflow");
}
