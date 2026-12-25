-- The instances of Read for the types that Data.Monoid and Data.Semigroup share (ADR 0197).
module GHC.Internal.Read.Semigroup () where

import GHC.Internal.Data.Semigroup.Internal
import GHC.Internal.Read
import Prelude

instance Read All where
  readPrec = readRecord "All" "getAll" All
  readListPrec = readListPrecDefault
  readList = readListDefault

instance Read Any where
  readPrec = readRecord "Any" "getAny" Any
  readListPrec = readListPrecDefault
  readList = readListDefault

instance Read a => Read (Sum a) where
  readPrec = readRecord "Sum" "getSum" Sum
  readListPrec = readListPrecDefault
  readList = readListDefault

instance Read a => Read (Product a) where
  readPrec = readRecord "Product" "getProduct" Product
  readListPrec = readListPrecDefault
  readList = readListDefault

instance Read a => Read (Dual a) where
  readPrec = readRecord "Dual" "getDual" Dual
  readListPrec = readListPrecDefault
  readList = readListDefault

instance Read (f a) => Read (Alt f a) where
  readPrec = readRecord "Alt" "getAlt" Alt
  readListPrec = readListPrecDefault
  readList = readListDefault
