{-# LANGUAGE MagicHash #-}
{-# LANGUAGE CPP #-}
-- Foreign.Ptr (ADR 0132, ADR 0184, ADR 0297).
#ifdef MIMOID_FFI
module Foreign.Ptr
  ( Ptr (..)
  , nullPtr
  , castPtr
  , plusPtr
  , minusPtr
  , alignPtr
  , FunPtr (..)
  , nullFunPtr
  , castFunPtr
  , castFunPtrToPtr
  , castPtrToFunPtr
  , WordPtr (..)
  , IntPtr (..)
  , ptrToWordPtr
  , wordPtrToPtr
  , ptrToIntPtr
  , intPtrToPtr
  ) where

import Data.Bits
import Foreign.Storable (Storable (..))
import GHC.Ix (Ix (..))
import GHC.Internal.Ptr

#include "CTypes.h"

C_NUMBER(WordPtr, Word)
C_INTEGRAL(WordPtr, Word)

C_NUMBER(IntPtr, Int)
C_INTEGRAL(IntPtr, Int)

ptrToWordPtr :: Ptr a -> WordPtr
ptrToWordPtr p = WordPtr (fromIntegral (ptrInt p))

wordPtrToPtr :: WordPtr -> Ptr a
wordPtrToPtr (WordPtr w) = intPtr (fromIntegral w)

ptrToIntPtr :: Ptr a -> IntPtr
ptrToIntPtr p = IntPtr (ptrInt p)

intPtrToPtr :: IntPtr -> Ptr a
intPtrToPtr (IntPtr n) = intPtr n
#else
module Foreign.Ptr
  ( Ptr (..)
  , nullPtr
  , castPtr
  , plusPtr
  , minusPtr
  ) where

import GHC.Exts (Int (..), Ptr (..), minusAddr#, nullAddr#, plusAddr#)

nullPtr :: Ptr a
nullPtr = Ptr nullAddr#

castPtr :: Ptr a -> Ptr b
castPtr (Ptr a) = Ptr a

plusPtr :: Ptr a -> Int -> Ptr b
plusPtr (Ptr a) (I# d) = Ptr (plusAddr# a d)

minusPtr :: Ptr a -> Ptr b -> Int
minusPtr (Ptr a) (Ptr b) = I# (minusAddr# a b)
#endif
