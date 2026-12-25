-- The instances of Read for the types of Data.Monoid (ADR 0197).
module GHC.Internal.Read.Monoid () where

import Data.Monoid (Ap (..), First (..), Last (..))
import GHC.Internal.Read
import Prelude

instance Read a => Read (First a) where
  readPrec = readRecord "First" "getFirst" First
  readListPrec = readListPrecDefault
  readList = readListDefault

instance Read a => Read (Last a) where
  readPrec = readRecord "Last" "getLast" Last
  readListPrec = readListPrecDefault
  readList = readListDefault

instance Read (f a) => Read (Ap f a) where
  readPrec = readRecord "Ap" "getAp" Ap
  readListPrec = readListPrecDefault
  readList = readListDefault
