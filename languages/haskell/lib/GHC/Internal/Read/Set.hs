-- The instances of Read for the types of Data.Set (ADR 0199), from containers 0.7.
module GHC.Internal.Read.Set () where

import Data.Set.Internal (Set, fromList)
import GHC.Internal.Read
import Prelude

instance (Read a, Ord a) => Read (Set a) where
  readPrec = parens (prec 10 (do
    expectP (Ident "fromList")
    xs <- readPrec
    return (fromList xs)))
  readListPrec = readListPrecDefault
  readList = readListDefault
