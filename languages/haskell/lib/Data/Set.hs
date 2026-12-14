-- Sets (ADR 0049): the functions that peg-runtime and the existing programs use, on
-- the weight-balanced trees of Data.Set.Internal.
module Data.Set (Set, empty, singleton, union, toAscList, fromList, foldl') where

import Prelude hiding (foldl')
import Data.Set.Internal
