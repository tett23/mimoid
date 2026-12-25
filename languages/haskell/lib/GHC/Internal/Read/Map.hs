-- The instances of Read for the types of Data.Map (ADR 0199), from containers 0.7.
module GHC.Internal.Read.Map () where

import Data.Functor.Classes (Read1 (..), readsData, readsUnaryWith)
import Data.Map.Internal (Map, fromList)
import GHC.Internal.Read
import Prelude

instance (Ord k, Read k, Read e) => Read (Map k e) where
  readPrec = parens (prec 10 (do
    expectP (Ident "fromList")
    xs <- readPrec
    return (fromList xs)))
  readListPrec = readListPrecDefault
  readList = readListDefault

instance (Ord k, Read k) => Read1 (Map k) where
  liftReadsPrec rp rl = readsData $
      readsUnaryWith (liftReadsPrec rp' rl') "fromList" fromList
    where
      rp' = liftReadsPrec rp rl
      rl' = liftReadList rp rl
