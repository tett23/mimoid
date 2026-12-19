-- Sets (ADR 0049, ADR 0069).
module Data.Set
  ( Set
  , empty
  , singleton
  , insert
  , member
  , notMember
  , delete
  , null
  , size
  , union
  , unions
  , intersection
  , difference
  , disjoint
  , map
  , filter
  , toAscList
  , toList
  , elems
  , fromList
  , foldl'
  ) where

import Prelude hiding (null, foldl', map, filter, toList)
import Data.Set.Internal
