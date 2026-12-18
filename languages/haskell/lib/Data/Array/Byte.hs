-- Managed byte arrays without exposing GHC unboxed ByteArray# (ADR 0135).
module Data.Array.Byte
  ( ByteArray (..)
  , sizeofByteArray
  , indexByteArray
  , byteArrayFromList
  ) where

import Prelude
import Data.ByteString (ByteString)
import qualified Data.ByteString as BS
import qualified Data.ByteString.Internal as BSI
import Data.Word (Word8)

newtype ByteArray = ByteArray ByteString

sizeofByteArray :: ByteArray -> Int
sizeofByteArray (ByteArray bs) = BSI.length bs

indexByteArray :: ByteArray -> Int -> Word8
indexByteArray (ByteArray bs) i =
  if i < 0 || i >= BSI.length bs
    then error "Data.Array.Byte.indexByteArray: index out of bounds"
    else BSI.unsafeIndex bs i

byteArrayFromList :: [Word8] -> ByteArray
byteArrayFromList xs = ByteArray (BS.pack xs)

instance Eq ByteArray where
  (ByteArray a) == (ByteArray b) = a == b

instance Show ByteArray where
  showsPrec d (ByteArray bs) =
    showParen (d > 10) (showString "byteArrayFromList " . shows (BS.unpack bs))
