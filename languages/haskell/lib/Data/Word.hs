-- Unsigned integer types (ADR 0049, ADR 0069).
module Data.Word
  ( Word8
  , Word16
  , Word32
  , Word64
  , byteSwap16
  , byteSwap32
  , byteSwap64
  ) where

import Data.Bits ((.&.), (.|.), shiftL, shiftR)

type Word8 = Int
type Word16 = Int
type Word32 = Int
type Word64 = Int

byteSwap16 :: Word16 -> Word16
byteSwap16 w = ((w .&. 255) `shiftL` 8) .|. ((w `shiftR` 8) .&. 255)

byteSwap32 :: Word32 -> Word32
byteSwap32 w =
  ((w .&. 255) `shiftL` 24)
    .|. (((w `shiftR` 8) .&. 255) `shiftL` 16)
    .|. (((w `shiftR` 16) .&. 255) `shiftL` 8)
    .|. ((w `shiftR` 24) .&. 255)

byteSwap64 :: Word64 -> Word64
byteSwap64 w =
  ((w .&. 255) `shiftL` 56)
    .|. (((w `shiftR` 8) .&. 255) `shiftL` 48)
    .|. (((w `shiftR` 16) .&. 255) `shiftL` 40)
    .|. (((w `shiftR` 24) .&. 255) `shiftL` 32)
    .|. (((w `shiftR` 32) .&. 255) `shiftL` 24)
    .|. (((w `shiftR` 40) .&. 255) `shiftL` 16)
    .|. (((w `shiftR` 48) .&. 255) `shiftL` 8)
    .|. ((w `shiftR` 56) .&. 255)
