-- The byte arrays of Text (ADR 0049, ADR 0132): ByteArray of Data.Array.Byte.
module Data.Text.Array
  ( Array
  , unsafeIndex
  , byteAt
  , fromByteString
  , toByteString
  ) where

import Data.Array.Byte (ByteArray (..), indexByteArray)
import qualified Data.ByteString.Internal as B
import Data.Word (Word8)
import Unsafe.Coerce (unsafeCoerce)

type Array = ByteArray

prim'narrowWord8 :: Int -> Word8

unsafeIndex :: Array -> Int -> Word8
unsafeIndex a i = prim'narrowWord8 (byteAt a i)

-- The byte as an Int from 0 to 255.
byteAt :: Array -> Int -> Int
byteAt a i = B.unsafeIndex (toByteString a) i

fromByteString :: B.ByteString -> Array
fromByteString = unsafeCoerce

toByteString :: Array -> B.ByteString
toByteString = unsafeCoerce
