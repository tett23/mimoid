-- The instances of Read for the types of Data.Semigroup (ADR 0197).
module GHC.Internal.Read.DataSemigroup () where

import Data.Semigroup (Arg (..), First (..), Last (..), Max (..), Min (..), WrappedMonoid (..))
import GHC.Internal.Read
import Prelude

instance Read a => Read (Min a) where
  readPrec = readRecord "Min" "getMin" Min
  readListPrec = readListPrecDefault
  readList = readListDefault

instance Read a => Read (Max a) where
  readPrec = readRecord "Max" "getMax" Max
  readListPrec = readListPrecDefault
  readList = readListDefault

instance Read a => Read (First a) where
  readPrec = readRecord "First" "getFirst" First
  readListPrec = readListPrecDefault
  readList = readListDefault

instance Read a => Read (Last a) where
  readPrec = readRecord "Last" "getLast" Last
  readListPrec = readListPrecDefault
  readList = readListDefault

instance Read m => Read (WrappedMonoid m) where
  readPrec = readRecord "WrapMonoid" "unwrapMonoid" WrapMonoid
  readListPrec = readListPrecDefault
  readList = readListDefault

instance (Read a, Read b) => Read (Arg a b) where
  readPrec = parens (prec 10 (do
    expectP (Ident "Arg")
    x <- step readPrec
    y <- step readPrec
    return (Arg x y)))
  readListPrec = readListPrecDefault
  readList = readListDefault
