{-# LANGUAGE MagicHash #-}
{-# LANGUAGE UnboxedTuples #-}
{-# LANGUAGE CPP #-}
-- Data.ByteString.Unsafe (ADR 0132): CStringLen / Ptr ByteString interop.
module Data.ByteString.Unsafe
  ( unsafeIndex
  , unsafeHead
  , unsafeTail
  , unsafeTake
  , unsafeDrop
#ifdef MIMOID_FFI
  , unsafeUseAsCString
  , unsafePackCString
#endif
  , unsafeUseAsCStringLen
  , unsafePackCStringLen
  , unsafePackMallocCStringLen
  ) where

import qualified Data.ByteString as BS
import qualified Data.ByteString.Internal as BSI
import Data.Word (Word8)
import Foreign.Ptr (Ptr (..), castPtr)
import GHC.Exts
  ( Addr# (..)
  , Int (..)
  , Int#
  , MutableByteArray#
  , RealWorld
  , copyAddrToAddrNonOverlapping#
  , unsafeCoerce#
  )
import GHC.ForeignPtr (ForeignPtr (..), ForeignPtrContents (..))
import GHC.IO (IO (..))
#ifdef MIMOID_FFI
import Data.ByteString.CString (packCString, packCStringLen, unsafeUseAsCStringLen)
import Foreign.C.String (CString, CStringLen)
import Foreign.Marshal.Alloc (free)
#endif

prim'bytesLen :: MutableByteArray# RealWorld -> Int#
prim'narrowWord8 :: Int -> Word8

#ifndef MIMOID_FFI
type CStringLen = (Ptr Char, Int)
#endif

unsafeIndex :: BSI.ByteString -> Int -> Word8
unsafeIndex bs i = prim'narrowWord8 (BSI.unsafeIndex bs i)

unsafeHead :: BSI.ByteString -> Word8
unsafeHead bs = unsafeIndex bs 0

unsafeTail :: BSI.ByteString -> BSI.ByteString
unsafeTail bs = unsafeDrop 1 bs

unsafeTake :: Int -> BSI.ByteString -> BSI.ByteString
unsafeTake n bs = BS.take n bs

unsafeDrop :: Int -> BSI.ByteString -> BSI.ByteString
unsafeDrop n bs = BS.drop n bs

#ifdef MIMOID_FFI
-- C memory is copied: a ByteString is always a byte array of Haskell (ADR 0184).
unsafePackCStringLen :: CStringLen -> IO BSI.ByteString
unsafePackCStringLen = packCStringLen

unsafePackCString :: CString -> IO BSI.ByteString
unsafePackCString = packCString

unsafePackMallocCStringLen :: CStringLen -> IO BSI.ByteString
unsafePackMallocCStringLen (p, n) = do
  b <- packCStringLen (p, n)
  free p
  pure b

unsafeUseAsCString :: BSI.ByteString -> (CString -> IO a) -> IO a
unsafeUseAsCString b f = unsafeUseAsCStringLen b (\(p, _) -> f p)
#else
unsafeUseAsCStringLen :: BSI.ByteString -> (CStringLen -> IO a) -> IO a
unsafeUseAsCStringLen (BSI.BS (ForeignPtr addr# _) len) f =
  f (castPtr (Ptr addr#), len)

unsafePackCStringLen :: CStringLen -> IO BSI.ByteString
unsafePackCStringLen (Ptr (Addr# src _ soff), I# len) = do
  let n = I# len
  if n <= 0
    then pure BS.empty
    else pure (BSI.unsafeCreate n (\dst -> IO (\s0 -> (# copyAddrToAddrNonOverlapping# (Addr# src (unsafeCoerce# ()) soff) (Addr# (unsafeCoerce# dst) (unsafeCoerce# ()) 0#) len s0, () #))))

unsafePackMallocCStringLen :: CStringLen -> IO BSI.ByteString
unsafePackMallocCStringLen (Ptr (Addr# buf _ off), len) =
  if len <= 0
    then pure BS.empty
    else
      let fullLen = I# (prim'bytesLen buf)
       in if I# off == 0 && len == fullLen
            then pure (unsafeCoerce# buf)
            else unsafePackCStringLen (Ptr (Addr# buf (unsafeCoerce# ()) off), len)
#endif
