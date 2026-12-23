-- Maps from Int keys with strict values (ADR 0049, ADR 0199): the functions of
-- Data.Map.Strict.Internal on the type of Data.IntMap.Internal.
module Data.IntMap.Strict
  ( IntMap
  , (!)
  , (!?)
  , (\\)
  , findMin
  , findMax
  , empty
  , unions
  , keysSet
  , size
  , null
  , lookup
  , findWithDefault
  , member
  , notMember
  , lookupLT
  , lookupGT
  , lookupLE
  , lookupGE
  , delete
  , union
  , difference
  , intersection
  , foldr
  , foldl
  , foldr'
  , foldl'
  , foldrWithKey
  , foldlWithKey
  , foldrWithKey'
  , foldlWithKey'
  , toList
  , toAscList
  , toDescList
  , assocs
  , elems
  , keys
  , filter
  , filterWithKey
  , partition
  , split
  , lookupMin
  , lookupMax
  , deleteMin
  , deleteMax
  , minViewWithKey
  , maxViewWithKey
  , minView
  , maxView
  , singleton
  , insert
  , insertWith
  , insertWithKey
  , adjust
  , update
  , alter
  , unionWith
  , intersectionWith
  , map
  , mapWithKey
  , mapMaybe
  , fromList
  , fromListWith
  , fromAscList
  , fromDistinctAscList
  , unionsWith
  , fromSet
  ) where

import Prelude hiding (filter, foldl, foldl', foldr, lookup, map, null, toList)
import qualified Prelude as P
import Data.IntMap.Internal hiding
  ( singleton, insert, insertWith, insertWithKey, adjust, update, alter, unionWith,
    intersectionWith, map, mapWithKey, mapMaybe, fromList, fromListWith, fromAscList,
    fromDistinctAscList, unionsWith, fromSet )
import Data.IntSet.Internal (IntSet (..))
import qualified Data.Map.Strict.Internal as S

singleton :: Int -> a -> IntMap a
singleton w x = IntMap (S.singleton w x)

insert :: Int -> a -> IntMap a -> IntMap a
insert w x (IntMap m) = IntMap (S.insert w x m)

insertWith :: (a -> a -> a) -> Int -> a -> IntMap a -> IntMap a
insertWith w x y (IntMap m) = IntMap (S.insertWith w x y m)

insertWithKey :: (Int -> a -> a -> a) -> Int -> a -> IntMap a -> IntMap a
insertWithKey w x y (IntMap m) = IntMap (S.insertWithKey w x y m)

adjust :: (a -> a) -> Int -> IntMap a -> IntMap a
adjust w x (IntMap m) = IntMap (S.adjust w x m)

update :: (a -> Maybe a) -> Int -> IntMap a -> IntMap a
update w x (IntMap m) = IntMap (S.update w x m)

alter :: (Maybe a -> Maybe a) -> Int -> IntMap a -> IntMap a
alter w x (IntMap m) = IntMap (S.alter w x m)

unionWith :: (a -> a -> a) -> IntMap a -> IntMap a -> IntMap a
unionWith w (IntMap m1) (IntMap m2) = IntMap (S.unionWith w m1 m2)

intersectionWith :: (a -> b -> c) -> IntMap a -> IntMap b -> IntMap c
intersectionWith w (IntMap m1) (IntMap m2) = IntMap (S.intersectionWith w m1 m2)

map :: (a -> b) -> IntMap a -> IntMap b
map w (IntMap m) = IntMap (S.map w m)

mapWithKey :: (Int -> a -> b) -> IntMap a -> IntMap b
mapWithKey w (IntMap m) = IntMap (S.mapWithKey w m)

mapMaybe :: (a -> Maybe b) -> IntMap a -> IntMap b
mapMaybe w (IntMap m) = IntMap (S.mapMaybe w m)

fromList :: [(Int, a)] -> IntMap a
fromList w = IntMap (S.fromList w)

fromListWith :: (a -> a -> a) -> [(Int, a)] -> IntMap a
fromListWith w x = IntMap (S.fromListWith w x)

fromAscList :: [(Int, a)] -> IntMap a
fromAscList w = IntMap (S.fromAscList (evaluated w))

fromDistinctAscList :: [(Int, a)] -> IntMap a
fromDistinctAscList w = IntMap (S.fromDistinctAscList (evaluated w))

unionsWith :: Foldable f => (a -> a -> a) -> f (IntMap a) -> IntMap a
unionsWith f ts = P.foldl' (unionWith f) empty ts

fromSet :: (Int -> a) -> IntSet -> IntMap a
fromSet f (IntSet s) = IntMap (S.fromSet f s)

-- The same list, whose values are evaluated with its cells.
evaluated :: [(Int, a)] -> [(Int, a)]
evaluated [] = []
evaluated ((k, x) : rest) = prim'seq x ((k, x) : evaluated rest)
