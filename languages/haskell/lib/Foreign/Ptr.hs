{-# LANGUAGE MagicHash #-}
-- Foreign.Ptr (ADR 0132).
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
