-- The C `int` type shared by GHC.Internal.Exception and Foreign.C.Types.
module GHC.Internal.CInt (CInt (..)) where

import GHC.Int (Int32)

newtype CInt = CInt Int32

instance Eq CInt where
  CInt a == CInt b = a == b
  CInt a /= CInt b = a /= b
