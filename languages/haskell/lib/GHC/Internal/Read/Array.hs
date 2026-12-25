-- The instance of Read for Array, from GHC.Internal.Arr of ghc-internal 9.1003.0 (ADR 0205).
module GHC.Internal.Read.Array () where

import GHC.Arr (Array, Ix, array)
import GHC.Internal.Read
import Prelude

instance (Ix a, Read a, Read b) => Read (Array a b) where
  readPrec = parens (prec 10 (do
    expectP (Ident "array")
    theBounds <- step readPrec
    vals <- step readPrec
    return (array theBounds vals)))
  readListPrec = readListPrecDefault
  readList = readListDefault
