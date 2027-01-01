//! ADR 0353: Storable element offsets scale by sizeOf and use byte-offset methods.

use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

const SOURCE: &str = r#"
module Main where

import Data.Word (Word8)
import Foreign.Marshal.Alloc (allocaBytes)
import Foreign.Ptr (Ptr, castPtr)
import Foreign.Storable

newtype RGB = RGB Word8

instance Storable RGB where
  sizeOf _ = 3
  alignment _ = 1
  peek p = do
    n <- peekByteOff p 0
    return (RGB n)
  poke p (RGB n) = pokeByteOff p 0 n
  peekByteOff p offset = do
    n <- peekByteOff p (offset + 1) :: IO Word8
    return (RGB n)
  pokeByteOff p offset (RGB n) = pokeByteOff p (offset + 1) n

main :: IO ()
main = allocaBytes 8 $ \p -> do
  let q = castPtr p :: Ptr RGB
  mapM_ (\offset -> pokeByteOff p offset (0 :: Word8)) [0 .. 7]
  pokeElemOff q 0 (RGB 42)
  pokeElemOff q 1 (RGB 43)
  RGB x <- peekElemOff q 0
  RGB y <- peekElemOff q 1
  bytes <- mapM (\offset -> peekByteOff p offset :: IO Word8) [0 .. 7]
  print (x, y, bytes)
"#;

#[test]
fn adr0353_i1_storable_element_offsets_use_the_instance() {
    let modules = compile_program(&[SourceText::utf8("Main.hs", SOURCE)]).expect("compile");
    assert_e2e_wasm_and_native(&modules, "(42,43,[0,42,0,0,43,0,0,0])\n");
}
