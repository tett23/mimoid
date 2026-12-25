-- Made from src/Data/Binary/Builder.hs of binary 0.8.9.3 by
-- scripts/import-binary.sh and scripts/binary.patch (ADR 0207). Do not edit.
--
-- Copyright   : Lennart Kolmodin, Ross Paterson
-- License     :  BSD3 (see NOTICE)

{-# LANGUAGE CPP, MagicHash #-}
{-# LANGUAGE Safe #-}

module Data.Binary.Builder (
      Builder
    , toLazyByteString

    , empty
    , singleton
    , append
    , fromByteString
    , fromLazyByteString

    , fromShortByteString

    , flush

    , putWord16be
    , putWord32be
    , putWord64be
    , putInt16be
    , putInt32be
    , putInt64be

    , putWord16le
    , putWord32le
    , putWord64le
    , putInt16le
    , putInt32le
    , putInt64le

    , putWordhost
    , putWord16host
    , putWord32host
    , putWord64host
    , putInthost
    , putInt16host
    , putInt32host
    , putInt64host

    , putCharUtf8
    , putStringUtf8
    ) where

import qualified Data.ByteString      as S
import qualified Data.ByteString.Lazy as L

import qualified Data.ByteString.Short as T

import qualified Data.ByteString.Builder as B
import Data.ByteString.Builder ( Builder, toLazyByteString )
import Data.Monoid
import Data.Word
import Data.Int
import Prelude

empty :: Builder
empty = mempty
{-# INLINE empty #-}

flush :: Builder
flush = mempty

singleton :: Word8 -> Builder
singleton = B.word8
{-# INLINE singleton #-}

append :: Builder -> Builder -> Builder
append = mappend
{-# INLINE append #-}

fromByteString :: S.ByteString -> Builder
fromByteString = B.byteString
{-# INLINE fromByteString #-}

fromLazyByteString :: L.ByteString -> Builder
fromLazyByteString = B.lazyByteString
{-# INLINE fromLazyByteString #-}

fromShortByteString :: T.ShortByteString -> Builder
fromShortByteString = B.shortByteString
{-# INLINE fromShortByteString #-}

putWord16be :: Word16 -> Builder
putWord16be = B.word16BE
{-# INLINE putWord16be #-}

putWord16le :: Word16 -> Builder
putWord16le = B.word16LE
{-# INLINE putWord16le #-}

putWord32be :: Word32 -> Builder
putWord32be = B.word32BE
{-# INLINE putWord32be #-}

putWord32le :: Word32 -> Builder
putWord32le = B.word32LE
{-# INLINE putWord32le #-}

putWord64be :: Word64 -> Builder
putWord64be = B.word64BE
{-# INLINE putWord64be #-}

putWord64le :: Word64 -> Builder
putWord64le = B.word64LE
{-# INLINE putWord64le #-}

putInt16be :: Int16 -> Builder
putInt16be = B.int16BE
{-# INLINE putInt16be #-}

putInt16le :: Int16 -> Builder
putInt16le = B.int16LE
{-# INLINE putInt16le #-}

putInt32be :: Int32 -> Builder
putInt32be = B.int32BE
{-# INLINE putInt32be #-}

putInt32le :: Int32 -> Builder
putInt32le = B.int32LE
{-# INLINE putInt32le #-}

putInt64be :: Int64 -> Builder
putInt64be = B.int64BE

putInt64le :: Int64 -> Builder
putInt64le = B.int64LE

putWordhost :: Word -> Builder
putWordhost = B.word64LE . fromIntegral
{-# INLINE putWordhost #-}

putWord16host :: Word16 -> Builder
putWord16host = B.word16LE
{-# INLINE putWord16host #-}

putWord32host :: Word32 -> Builder
putWord32host = B.word32LE
{-# INLINE putWord32host #-}

putWord64host :: Word64 -> Builder
putWord64host = B.word64LE
{-# INLINE putWord64host #-}

putInthost :: Int -> Builder
putInthost = B.int64LE . fromIntegral
{-# INLINE putInthost #-}

putInt16host :: Int16 -> Builder
putInt16host = B.int16LE
{-# INLINE putInt16host #-}

putInt32host :: Int32 -> Builder
putInt32host = B.int32LE
{-# INLINE putInt32host #-}

putInt64host :: Int64 -> Builder
putInt64host = B.int64LE
{-# INLINE putInt64host #-}

putCharUtf8 :: Char -> Builder
putCharUtf8 = B.charUtf8
{-# INLINE putCharUtf8 #-}

putStringUtf8 :: String -> Builder
putStringUtf8 = B.stringUtf8
{-# INLINE putStringUtf8 #-}
