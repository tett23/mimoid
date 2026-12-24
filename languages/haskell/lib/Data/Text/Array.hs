-- The byte arrays of Text (ADR 0049, ADR 0132): ByteArray of Data.Array.Byte.
module Data.Text.Array
  ( Array
  , unsafeIndex
  , byteAt
  , arrayOfBytes
  , bytesOfArray
  ) where

import Data.Array.Byte (ByteArray (..))
import Data.ByteString.Internal (Bytes)
import Data.Word (Word8)
import Unsafe.Coerce (unsafeCoerce)

type Array = ByteArray

prim'narrowWord8 :: Int -> Word8
prim'bytesGet :: Array -> Int -> Int

unsafeIndex :: Array -> Int -> Word8
unsafeIndex a i = prim'narrowWord8 (byteAt a i)

-- The byte as an Int from 0 to 255.
byteAt :: Array -> Int -> Int
byteAt a i = prim'bytesGet a i

-- The array is the bytes themselves, with no offset (ADR 0198). Only the base library sees
-- these two (`library_only` in `infer/exports.rs`).
arrayOfBytes :: Bytes -> Array
arrayOfBytes = unsafeCoerce

bytesOfArray :: Array -> Bytes
bytesOfArray = unsafeCoerce
