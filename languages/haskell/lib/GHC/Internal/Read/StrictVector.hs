-- The instances of Read for the type of Data.Vector.Strict (ADR 0206).
module GHC.Internal.Read.StrictVector () where

import Data.Functor.Classes (Read1 (..))
import Data.Vector.Strict (Vector, fromList)
import GHC.Internal.Read
import Prelude

instance Read a => Read (Vector a) where
  readPrec = fmap fromList readPrec
  readListPrec = readListPrecDefault

instance Read1 Vector where
  liftReadsPrec _ readLst _ s = [(fromList v, r) | (v, r) <- readLst s]
