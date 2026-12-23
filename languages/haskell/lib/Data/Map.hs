-- Finite maps (ADR 0135): re-exports Data.Map.Internal.
module Data.Map
  ( Map
  , null
  , size
  , empty
  , singleton
  , member
  , notMember
  , lookup
  , findWithDefault
  , (!)
  , insert
  , insertWith
  , adjust
  , delete
  , union
  , map
  , mapMaybe
  , elems
  , keys
  , toList
  , toAscList
  , fromList
  , filter
  , fromListWith
  , fromSet
  , keysSet
  , mapWithKey
  , foldlWithKey
  ) where

import Prelude hiding (lookup, map, null, toList)
import Data.Map.Internal
