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
  , elems
  , keys
  , toList
  , toAscList
  , fromList
  ) where

import Prelude hiding (lookup, map, null)
import Data.Map.Internal
