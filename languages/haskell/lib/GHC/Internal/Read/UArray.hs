-- The instance of Read for UArray, from Data.Array.Base of array 0.5.8.0 (ADR 0205).
module GHC.Internal.Read.UArray () where

import Data.Array.Base (IArray, UArray, array)
import Data.Ix (Ix)
import GHC.Internal.Read
import Prelude

instance (Ix ix, Read ix, Read e, IArray UArray e) => Read (UArray ix e) where
  readPrec = parens (prec 10 (do
    expectP (Ident "array")
    theBounds <- step readPrec
    vals <- step readPrec
    return (array theBounds vals)))
