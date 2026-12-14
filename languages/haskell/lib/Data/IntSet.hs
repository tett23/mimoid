-- Sets of Int (ADR 0049), on the weight-balanced trees of Data.Set.Internal.
module Data.IntSet (IntSet, empty, singleton, member, delete, null, union) where

import Prelude hiding (null)
import qualified Data.Set.Internal as S

newtype IntSet = IntSet (S.Set Int)

instance Eq IntSet where
  IntSet a == IntSet b = a == b

instance Show IntSet where
  showsPrec d (IntSet s) = showsPrec d s

empty :: IntSet
empty = IntSet S.empty

singleton :: Int -> IntSet
singleton x = IntSet (S.singleton x)

member :: Int -> IntSet -> Bool
member x (IntSet s) = S.member x s

delete :: Int -> IntSet -> IntSet
delete x (IntSet s) = IntSet (S.delete x s)

null :: IntSet -> Bool
null (IntSet s) = S.null s

union :: IntSet -> IntSet -> IntSet
union (IntSet a) (IntSet b) = IntSet (S.union a b)
