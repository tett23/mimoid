{-# LANGUAGE ForeignFunctionInterface #-}
module Main where

import qualified Data.ByteString as B
import qualified Data.ByteString.Internal as BI
import qualified Data.ByteString.Unsafe as U
import Data.Word (Word8)
import Foreign.C.Types (CInt (..), CSize (..))
import Foreign.C.String (CString)
import Foreign.ForeignPtr (mallocForeignPtrBytes, newForeignPtr_, withForeignPtr)
import Foreign.Ptr (Ptr, plusPtr)
import Foreign.Storable (pokeByteOff)

foreign import ccall unsafe "stdlib.h malloc" c_malloc :: CSize -> IO (Ptr Word8)
foreign import ccall unsafe "string.h strncmp" c_strncmp :: CString -> CString -> CSize -> IO CInt

fill :: Ptr Word8 -> Int -> IO ()
fill p n = mapM_ (\i -> pokeByteOff p i (fromIntegral (65 + i) :: Word8)) [0 .. n - 1]

main :: IO ()
main = do
  p <- c_malloc 6
  fill p 6
  raw <- newForeignPtr_ p
  inner <- newForeignPtr_ (p `plusPtr` 2)
  print (BI.BS raw 6, BI.BS raw 2)
  print (BI.BS inner 3, BI.BS raw 0)
  print (B.length (BI.BS inner 3), B.drop 1 (BI.BS inner 3))
  managed <- mallocForeignPtrBytes 5
  withForeignPtr managed (\q -> fill q 5)
  print (BI.BS managed 5, BI.BS managed 2, BI.BS managed 0)
  let b = B.drop 1 (BI.BS managed 5)
      c = B.take 3 (B.drop 2 (BI.BS raw 6))
  r <- U.unsafeUseAsCString b (\x -> U.unsafeUseAsCString c (\y -> c_strncmp (x `plusPtr` 1) y 3))
  print (b, c, r)
  n <- U.unsafeUseAsCStringLen (B.drop 4 b) (\(x, len) -> fmap (\_ -> len) (c_strncmp x x 0))
  print n
