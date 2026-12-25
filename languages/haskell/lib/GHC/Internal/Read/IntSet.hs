-- The instances of Read for the types of Data.IntSet (ADR 0199), from containers 0.7.
module GHC.Internal.Read.IntSet () where

import Data.IntSet.Internal (IntSet, fromList)
import GHC.Internal.Read
import Prelude

instance Read IntSet where
  readPrec = parens (prec 10 (do
    expectP (Ident "fromList")
    xs <- readPrec
    return (fromList xs)))
  readListPrec = readListPrecDefault
  readList = readListDefault
