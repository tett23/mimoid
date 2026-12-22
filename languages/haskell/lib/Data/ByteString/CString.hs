{-# LANGUAGE MagicHash #-}
{-# LANGUAGE UnboxedTuples #-}
-- Byte strings in and out of C memory, for Data.ByteString and Data.ByteString.Unsafe. A
-- module of mimoid, which only a program with foreign declarations uses (ADR 0184).
module Data.ByteString.CString
  ( packCString
  , packCStringLen
  , useAsCString
  , useAsCStringLen
  , unsafeUseAsCStringLen
  ) where

import Data.ByteString.Internal (ByteString (..), unsafeCreate)
import qualified Data.ByteString.Internal as Internal
import Data.Word (Word8)
import Foreign.C.String (CString, CStringLen)
import Foreign.Marshal.Alloc (allocaBytes)
import Foreign.Marshal.Array (lengthArray0)
import Foreign.Marshal.Utils (copyBytes)
import Foreign.Ptr (Ptr (..), castPtr)
import Foreign.Storable (Storable (..))
import GHC.Exts (Addr# (..), Int (..), emptySlots#, unsafeCoerce#)
import GHC.ForeignPtr (ForeignPtr (..), touchAddr#)

packCStringLen :: CStringLen -> IO ByteString
packCStringLen (p, n) =
  let b = unsafeCreate n (\dst -> copyBytes (Ptr (Addr# (unsafeCoerce# dst) emptySlots# 0#)) (castPtr p) n)
   in if n < 0 then error "packCStringLen: negative length" else b `seq` pure b

packCString :: CString -> IO ByteString
packCString p = lengthArray0 0 p >>= \n -> packCStringLen (p, n)

-- An empty string gets an array of length 1, because an array of length 0 looks like C memory.
unsafeUseAsCStringLen :: ByteString -> (CStringLen -> IO a) -> IO a
unsafeUseAsCStringLen b f =
  if Internal.length b == 0
    then allocaBytes 1 (\p -> f (p, 0))
    else case b of
      BS (ForeignPtr a _) n -> f (Ptr a, n) >>= \r -> touchAddr# a >> pure r

useAsCStringLen :: ByteString -> (CStringLen -> IO a) -> IO a
useAsCStringLen b f = useAsCString b (\p -> f (p, Internal.length b))

useAsCString :: ByteString -> (CString -> IO a) -> IO a
useAsCString b f =
  let n = Internal.length b
   in allocaBytes (n + 1) $ \p -> unsafeUseAsCStringLen b $ \(src, _) -> do
        copyBytes p src n
        pokeByteOff p n (0 :: Word8)
        f p
