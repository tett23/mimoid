-- Finite maps with strict values (ADR 0049): the functions that peg-runtime and the
-- existing programs use, on the weight-balanced trees of Data.Map.Internal.
module Data.Map.Strict
  ( Map
  , empty
  , singleton
  , insert
  , insertWith
  , lookup
  , findWithDefault
  , delete
  , union
  , elems
  , filter
  , fromList
  , fromListWith
  , fromSet
  , keys
  , keysSet
  , map
  , mapWithKey
  , member
  , null
  , toAscList
  , toList
  ) where

import Prelude hiding (filter, lookup, map, null)
import Data.Map.Internal
