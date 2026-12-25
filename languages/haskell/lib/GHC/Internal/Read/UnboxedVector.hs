-- The instances of Read for the type of Data.Vector.Unboxed (ADR 0206).
module GHC.Internal.Read.UnboxedVector () where

import Data.Vector.Unboxed (Unbox, Vector, fromList)
import GHC.Internal.Read
import Prelude

instance (Read a, Unbox a) => Read (Vector a) where
  readPrec = fmap fromList readPrec
  readListPrec = readListPrecDefault
