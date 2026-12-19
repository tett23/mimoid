-- Sets of Int (ADR 0049, ADR 0069).
module Data.IntSet
  ( IntSet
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
  , map
  , filter
  , fromList
  , toList
  , elems
  , foldl'
  , foldr
  ) where

import Prelude hiding (null, foldl', foldr, map, filter, toList)
import qualified Prelude as P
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

insert :: Int -> IntSet -> IntSet
insert x (IntSet s) = IntSet (S.insert x s)

member :: Int -> IntSet -> Bool
member x (IntSet s) = S.member x s

notMember :: Int -> IntSet -> Bool
notMember x (IntSet s) = S.notMember x s

delete :: Int -> IntSet -> IntSet
delete x (IntSet s) = IntSet (S.delete x s)

null :: IntSet -> Bool
null (IntSet s) = S.null s

size :: IntSet -> Int
size (IntSet s) = S.size s

union :: IntSet -> IntSet -> IntSet
union (IntSet a) (IntSet b) = IntSet (S.union a b)

unions :: [IntSet] -> IntSet
unions xs = P.foldl union empty xs

intersection :: IntSet -> IntSet -> IntSet
intersection (IntSet a) (IntSet b) = IntSet (S.intersection a b)

difference :: IntSet -> IntSet -> IntSet
difference (IntSet a) (IntSet b) = IntSet (S.difference a b)

map :: (Int -> Int) -> IntSet -> IntSet
map f (IntSet s) = IntSet (S.map f s)

filter :: (Int -> Bool) -> IntSet -> IntSet
filter p (IntSet s) = IntSet (S.filter p s)

fromList :: [Int] -> IntSet
fromList xs = IntSet (S.fromList xs)

toList :: IntSet -> [Int]
toList (IntSet s) = S.toAscList s

elems :: IntSet -> [Int]
elems = toList

foldl' :: (b -> Int -> b) -> b -> IntSet -> b
foldl' f z (IntSet s) = S.foldl' f z s

foldr :: (Int -> b -> b) -> b -> IntSet -> b
foldr f z (IntSet s) = P.foldr f z (S.toAscList s)
