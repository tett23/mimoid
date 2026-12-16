-- Maps from Int keys with strict values (ADR 0049), on the weight-balanced trees of
-- Data.Map.Internal.
module Data.IntMap.Strict (IntMap, empty, insert, insertWith, lookup, adjust, delete) where

import Prelude hiding (lookup)
import qualified Data.Map.Internal as M

newtype IntMap a = IntMap (M.Map Int a)

instance Eq a => Eq (IntMap a) where
  IntMap a == IntMap b = a == b

instance Show a => Show (IntMap a) where
  showsPrec d (IntMap m) = showsPrec d m

empty :: IntMap a
empty = IntMap M.empty

insert :: Int -> a -> IntMap a -> IntMap a
insert k x (IntMap m) = IntMap (M.insert k x m)

insertWith :: (a -> a -> a) -> Int -> a -> IntMap a -> IntMap a
insertWith f k x (IntMap m) = IntMap (M.insertWith f k x m)

lookup :: Int -> IntMap a -> Maybe a
lookup k (IntMap m) = M.lookup k m

adjust :: (a -> a) -> Int -> IntMap a -> IntMap a
adjust f k (IntMap m) = IntMap (M.adjust f k m)

delete :: Int -> IntMap a -> IntMap a
delete k (IntMap m) = IntMap (M.delete k m)
