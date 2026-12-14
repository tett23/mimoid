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
  ) where

import Prelude hiding (lookup)
import Data.Map.Internal
