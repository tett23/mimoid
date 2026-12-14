-- Unsigned integer types (ADR 0049). They are synonyms of Int: values do not wrap
-- around at the width of the type, and the functions that take them (`word8` of
-- Data.ByteString.Builder, for example) keep only the bits of the width.
module Data.Word (Word8, Word16, Word32, Word64) where

type Word8 = Int
type Word16 = Int
type Word32 = Int
type Word64 = Int
