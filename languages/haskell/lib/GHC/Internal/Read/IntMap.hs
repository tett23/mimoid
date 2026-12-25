-- The instances of Read for the types of Data.IntMap (ADR 0199), from containers 0.7.
module GHC.Internal.Read.IntMap () where

import Data.Functor.Classes (Read1 (..), readsData, readsUnaryWith)
import Data.IntMap.Internal (IntMap, fromList)
import GHC.Internal.Read
import Prelude

instance Read e => Read (IntMap e) where
  readPrec = parens (prec 10 (do
    expectP (Ident "fromList")
    xs <- readPrec
    return (fromList xs)))
  readListPrec = readListPrecDefault
  readList = readListDefault

instance Read1 IntMap where
  liftReadsPrec rp rl = readsData $
      readsUnaryWith (liftReadsPrec rp' rl') "fromList" fromList
    where
      rp' = liftReadsPrec rp rl
      rl' = liftReadList rp rl
