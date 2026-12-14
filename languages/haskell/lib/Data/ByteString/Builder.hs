-- Builders of byte strings (ADR 0049): a difference list of bytes. The `word` functions
-- write the low bits of their Int, big-endian.
module Data.ByteString.Builder
  ( Builder
  , byteString
  , word8
  , word16BE
  , word32BE
  , word64BE
  , toLazyByteString
  ) where

import Data.Bits ((.&.), shiftR)
import qualified Data.ByteString.Internal as S
import qualified Data.ByteString.Lazy as L
import Data.Word (Word8, Word16, Word32, Word64)

newtype Builder = Builder ([Int] -> [Int])

instance Semigroup Builder where
  Builder f <> Builder g = Builder (\rest -> f (g rest))

instance Monoid Builder where
  mempty = Builder (\rest -> rest)

byteString :: S.ByteString -> Builder
byteString b = Builder (\rest -> S.toBytes b ++ rest)

word8 :: Word8 -> Builder
word8 w = Builder (\rest -> (w .&. 255) : rest)

word16BE :: Word16 -> Builder
word16BE w = bigEndian 2 w

word32BE :: Word32 -> Builder
word32BE w = bigEndian 4 w

word64BE :: Word64 -> Builder
word64BE w = bigEndian 8 w

bigEndian :: Int -> Int -> Builder
bigEndian n w = Builder (\rest -> foldr (\i acc -> (shiftR w (8 * i) .&. 255) : acc) rest (reverse [0 .. n - 1]))

toLazyByteString :: Builder -> L.ByteString
toLazyByteString (Builder f) = L.fromStrict (S.fromBytes (f []))
