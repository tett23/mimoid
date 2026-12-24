{-# LANGUAGE MagicHash #-}
{-# LANGUAGE CPP #-}
-- GHC.ForeignPtr (ADR 0132, ADR 0184, ADR 0297).
#ifdef MIMOID_FFI
module GHC.ForeignPtr
  ( ForeignPtr (..)
  , ForeignPtrContents (..)
  , touchAddr#
  ) where

import Data.IORef (IORef)
import GHC.Exts (Addr#)
import GHC.Internal.Ptr (Ptr (..))

foreign import ccall unsafe "mimoid_ffi_touch" touchAddr# :: Addr# -> IO ()

-- `FinalizedForeignPtr` has the handles of the finalizers that have not run, the newest
-- first.
data ForeignPtrContents = PlainForeignPtr | FinalizedForeignPtr (IORef [Int])
data ForeignPtr a = ForeignPtr Addr# ForeignPtrContents

-- The instances are those of the address (ADR 0297).
address :: ForeignPtr a -> Ptr a
address (ForeignPtr a _) = Ptr a

instance Eq (ForeignPtr a) where
  p == q = address p == address q

instance Ord (ForeignPtr a) where
  compare p q = compare (address p) (address q)

instance Show (ForeignPtr a) where
  showsPrec d p = showsPrec d (address p)
#else
module GHC.ForeignPtr
  ( ForeignPtr (..)
  , ForeignPtrContents (..)
  ) where

import GHC.Exts (Addr#)

data ForeignPtrContents = PlainForeignPtr
data ForeignPtr a = ForeignPtr Addr# ForeignPtrContents
#endif
