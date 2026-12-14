-- The byte arrays of Text (ADR 0049): byte strings of Data.ByteString.Internal.
module Data.Text.Array (Array, unsafeIndex) where

import qualified Data.ByteString.Internal as B
import Data.Word (Word8)

type Array = B.ByteString

unsafeIndex :: Array -> Int -> Word8
unsafeIndex a i = B.unsafeIndex a i
