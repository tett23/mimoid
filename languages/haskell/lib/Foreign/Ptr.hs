{-# LANGUAGE MagicHash #-}
{-# LANGUAGE CPP #-}
-- Foreign.Ptr (ADR 0132, ADR 0184).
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

import GHC.Exts (Addr#, FunPtr (..), Int (..), Ptr (..), addrToInt#, minusAddr#, nullAddr#, plusAddr#, rawAddr#)
import Numeric (showHex)

nullPtr :: Ptr a
nullPtr = Ptr nullAddr#

castPtr :: Ptr a -> Ptr b
castPtr (Ptr a) = Ptr a

plusPtr :: Ptr a -> Int -> Ptr b
plusPtr (Ptr a) (I# d) = Ptr (plusAddr# a d)

minusPtr :: Ptr a -> Ptr b -> Int
minusPtr (Ptr a) (Ptr b) = I# (minusAddr# a b)

alignPtr :: Ptr a -> Int -> Ptr a
alignPtr p n =
  let r = ptrInt p `mod` n
   in if r == 0 then p else plusPtr p (n - r)

nullFunPtr :: FunPtr a
nullFunPtr = FunPtr nullAddr#

castFunPtr :: FunPtr a -> FunPtr b
castFunPtr (FunPtr a) = FunPtr a

castFunPtrToPtr :: FunPtr a -> Ptr b
castFunPtrToPtr (FunPtr a) = Ptr a

castPtrToFunPtr :: Ptr a -> FunPtr b
castPtrToFunPtr (Ptr a) = FunPtr a

newtype WordPtr = WordPtr Word deriving (Eq, Ord, Show)
newtype IntPtr = IntPtr Int deriving (Eq, Ord, Show)

ptrToWordPtr :: Ptr a -> WordPtr
ptrToWordPtr p = WordPtr (fromIntegral (ptrInt p))

wordPtrToPtr :: WordPtr -> Ptr a
wordPtrToPtr (WordPtr w) = intPtr (fromIntegral w)

ptrToIntPtr :: Ptr a -> IntPtr
ptrToIntPtr p = IntPtr (ptrInt p)

intPtrToPtr :: IntPtr -> Ptr a
intPtrToPtr (IntPtr n) = intPtr n

ptrInt :: Ptr a -> Int
intPtr :: Int -> Ptr a
ptrInt (Ptr a) = I# (addrToInt# a)
intPtr (I# n) = Ptr (rawAddr# n)

instance Eq (Ptr a) where
  a == b = ptrInt a == ptrInt b

instance Ord (Ptr a) where
  compare a b = compare (ptrWord a) (ptrWord b)

instance Show (Ptr a) where
  showsPrec _ p = showAddress (ptrWord p)

instance Eq (FunPtr a) where
  a == b = castFunPtrToPtr a == castFunPtrToPtr b

instance Ord (FunPtr a) where
  compare a b = compare (castFunPtrToPtr a) (castFunPtrToPtr b)

instance Show (FunPtr a) where
  showsPrec d p = showsPrec d (castFunPtrToPtr p)

ptrWord :: Ptr a -> Word
ptrWord p = fromIntegral (ptrInt p)

showAddress :: Word -> ShowS
showAddress w rest =
  let digits = showHex w ""
   in "0x" ++ replicate (16 - length digits) '0' ++ digits ++ rest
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
