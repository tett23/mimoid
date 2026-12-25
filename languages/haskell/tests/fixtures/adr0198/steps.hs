module Main where

import qualified Data.ByteString.Builder as BB
import Data.ByteString.Builder.Internal (BufferRange (..), bufferFull, builder)
import qualified Data.ByteString.Lazy as L
import Data.Word (Word8)
import Foreign.Ptr (minusPtr, plusPtr)
import Foreign.Storable (poke)

-- `n` bytes, one at a time, asking for a new buffer when one is full.
counted :: Int -> BB.Builder
counted n = builder (\k -> let
  step i (BufferRange p end)
    | i >= n = k (BufferRange p end)
    | end `minusPtr` p < 1 = return (bufferFull 1 p (step i))
    | otherwise = poke p (fromIntegral (i + 97) :: Word8) >> step (i + 1) (BufferRange (p `plusPtr` 1) end)
  in step 0)

main :: IO ()
main = do
  let bytes b = L.toStrict (BB.toLazyByteString b)
  print (bytes (counted 5))
  print (bytes (BB.word8 65 <> counted 3 <> BB.word8 66 <> counted 0 <> counted 1))
