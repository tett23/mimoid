module Main where

import qualified Data.ByteString as B
import qualified Data.ByteString.Char8 as C
import qualified Data.ByteString.Unsafe as U
import Data.Word (Word8)
import Foreign.Ptr (Ptr, castPtr, plusPtr)
import Foreign.Storable (peek, peekByteOff)

byte :: Ptr a -> Int -> IO Word8
byte = peekByteOff

-- No import of `Foreign.C`: the names of the byte strings are enough.
main :: IO ()
main = do
  let b = B.drop 1 (C.pack "xabc")
  B.useAsCString b (\p -> mapM (byte p) [0 .. 3]) >>= print
  B.useAsCStringLen b (\(p, n) -> B.packCStringLen (p `plusPtr` 1, n - 1)) >>= print
  B.useAsCString b C.packCString >>= print
  U.unsafeUseAsCString b (\p -> byte p 0) >>= print
  U.unsafeUseAsCStringLen B.empty (\(p, n) -> print (n, p == p))
  B.useAsCString B.empty (peek . castPtr) >>= \w -> print (w :: Word8)
