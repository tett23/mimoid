{-# LANGUAGE MagicHash #-}
{-# LANGUAGE CPP #-}
-- GHC.ForeignPtr (ADR 0132, ADR 0184).
#ifdef MIMOID_FFI
module GHC.ForeignPtr
  ( ForeignPtr (..)
  , ForeignPtrContents (..)
  , touchAddr#
  ) where

import GHC.Exts (Addr#)
import Data.IORef (IORef)

foreign import ccall unsafe "mimoid_ffi_touch" touchAddr# :: Addr# -> IO ()

-- `FinalizedForeignPtr` has the handles of the finalizers that have not run, the newest
-- first.
data ForeignPtrContents = PlainForeignPtr | FinalizedForeignPtr (IORef [Int])
data ForeignPtr a = ForeignPtr Addr# ForeignPtrContents
#else
module GHC.ForeignPtr
  ( ForeignPtr (..)
  , ForeignPtrContents (..)
  ) where

import GHC.Exts (Addr#)

data ForeignPtrContents = PlainForeignPtr
data ForeignPtr a = ForeignPtr Addr# ForeignPtrContents
#endif
