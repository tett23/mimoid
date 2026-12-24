{-# LANGUAGE MagicHash, PatternSynonyms, ViewPatterns #-}
-- The constructors that GHC gives the integer types of fixed width. mimoid implements those
-- types itself (ADR 0173), so they are pattern synonyms here. The arrays of Data.Array.Base use
-- them (ADR 0205); GHC.Int and GHC.Word do not export them.
module GHC.Internal.FixedWidth
  ( pattern I8#
  , pattern I16#
  , pattern I32#
  , pattern I64#
  , pattern W8#
  , pattern W16#
  , pattern W32#
  , pattern W64#
  ) where

import GHC.Exts
import GHC.Int (Int16, Int32, Int64, Int8)
import GHC.Word (Word16, Word32, Word64, Word8)

pattern I8# :: Int8# -> Int8
pattern I8# x <- (unInt8 -> x) where I8# x = unsafeCoerce# x
{-# COMPLETE I8# #-}

{-# INLINE unInt8 #-}
unInt8 :: Int8 -> Int8#
unInt8 x = unsafeCoerce# x

pattern I16# :: Int16# -> Int16
pattern I16# x <- (unInt16 -> x) where I16# x = unsafeCoerce# x
{-# COMPLETE I16# #-}

{-# INLINE unInt16 #-}
unInt16 :: Int16 -> Int16#
unInt16 x = unsafeCoerce# x

pattern I32# :: Int32# -> Int32
pattern I32# x <- (unInt32 -> x) where I32# x = unsafeCoerce# x
{-# COMPLETE I32# #-}

{-# INLINE unInt32 #-}
unInt32 :: Int32 -> Int32#
unInt32 x = unsafeCoerce# x

pattern I64# :: Int64# -> Int64
pattern I64# x <- (unInt64 -> x) where I64# x = unsafeCoerce# x
{-# COMPLETE I64# #-}

{-# INLINE unInt64 #-}
unInt64 :: Int64 -> Int64#
unInt64 x = unsafeCoerce# x

pattern W8# :: Word8# -> Word8
pattern W8# x <- (unWord8 -> x) where W8# x = unsafeCoerce# x
{-# COMPLETE W8# #-}

{-# INLINE unWord8 #-}
unWord8 :: Word8 -> Word8#
unWord8 x = unsafeCoerce# x

pattern W16# :: Word16# -> Word16
pattern W16# x <- (unWord16 -> x) where W16# x = unsafeCoerce# x
{-# COMPLETE W16# #-}

{-# INLINE unWord16 #-}
unWord16 :: Word16 -> Word16#
unWord16 x = unsafeCoerce# x

pattern W32# :: Word32# -> Word32
pattern W32# x <- (unWord32 -> x) where W32# x = unsafeCoerce# x
{-# COMPLETE W32# #-}

{-# INLINE unWord32 #-}
unWord32 :: Word32 -> Word32#
unWord32 x = unsafeCoerce# x

pattern W64# :: Word64# -> Word64
pattern W64# x <- (unWord64 -> x) where W64# x = unsafeCoerce# x
{-# COMPLETE W64# #-}

{-# INLINE unWord64 #-}
unWord64 :: Word64 -> Word64#
unWord64 x = unsafeCoerce# x
