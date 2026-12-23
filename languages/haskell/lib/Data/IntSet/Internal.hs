-- Sets of Int (ADR 0049, ADR 0069), on the weight-balanced trees of Data.Set.Internal.
module Data.IntSet.Internal where

import Prelude hiding (filter, foldl, foldl', foldr, map, null, toList)
import qualified Prelude as P
import qualified Data.Set.Internal as S

infixl 9 \\

-- Not a `newtype`, whose construction would not evaluate the tree: the frontend keeps the
-- constructor of a `newtype`.
data IntSet = IntSet !(S.Set Int)

instance Eq IntSet where
  IntSet a == IntSet b = a == b

instance Ord IntSet where
  compare (IntSet a) (IntSet b) = compare a b

instance Show IntSet where
  showsPrec d (IntSet s) = showsPrec d s

instance Semigroup IntSet where
  (<>) = union

instance Monoid IntSet where
  mempty = empty
  mconcat = unions

empty :: IntSet
empty = IntSet S.empty

unions :: Foldable f => f IntSet -> IntSet
unions ts = P.foldl' union empty ts

(\\) :: IntSet -> IntSet -> IntSet
(\\) = difference

findMin :: IntSet -> Int
findMin (IntSet s) = case S.lookupMin s of
  Just x -> x
  Nothing -> error "findMin: empty set has no minimal element"

findMax :: IntSet -> Int
findMax (IntSet s) = case S.lookupMax s of
  Just x -> x
  Nothing -> error "findMax: empty set has no maximal element"

singleton :: Int -> IntSet
singleton w = IntSet (S.singleton w)

insert :: Int -> IntSet -> IntSet
insert w (IntSet m) = IntSet (S.insert w m)

member :: Int -> IntSet -> Bool
member w (IntSet m) = S.member w m

notMember :: Int -> IntSet -> Bool
notMember w (IntSet m) = S.notMember w m

lookupLT :: Int -> IntSet -> Maybe Int
lookupLT w (IntSet m) = S.lookupLT w m

lookupGT :: Int -> IntSet -> Maybe Int
lookupGT w (IntSet m) = S.lookupGT w m

lookupLE :: Int -> IntSet -> Maybe Int
lookupLE w (IntSet m) = S.lookupLE w m

lookupGE :: Int -> IntSet -> Maybe Int
lookupGE w (IntSet m) = S.lookupGE w m

delete :: Int -> IntSet -> IntSet
delete w (IntSet m) = IntSet (S.delete w m)

null :: IntSet -> Bool
null (IntSet m) = S.null m

size :: IntSet -> Int
size (IntSet m) = S.size m

union :: IntSet -> IntSet -> IntSet
union (IntSet m0) (IntSet m1) = IntSet (S.union m0 m1)

intersection :: IntSet -> IntSet -> IntSet
intersection (IntSet m0) (IntSet m1) = IntSet (S.intersection m0 m1)

difference :: IntSet -> IntSet -> IntSet
difference (IntSet m0) (IntSet m1) = IntSet (S.difference m0 m1)

disjoint :: IntSet -> IntSet -> Bool
disjoint (IntSet m0) (IntSet m1) = S.disjoint m0 m1

isSubsetOf :: IntSet -> IntSet -> Bool
isSubsetOf (IntSet m0) (IntSet m1) = S.isSubsetOf m0 m1

isProperSubsetOf :: IntSet -> IntSet -> Bool
isProperSubsetOf (IntSet m0) (IntSet m1) = S.isProperSubsetOf m0 m1

map :: (Int -> Int) -> IntSet -> IntSet
map w (IntSet m) = IntSet (S.map w m)

filter :: (Int -> Bool) -> IntSet -> IntSet
filter w (IntSet m) = IntSet (S.filter w m)

partition :: (Int -> Bool) -> IntSet -> (IntSet, IntSet)
partition w (IntSet m) = case S.partition w m of (l, r) -> (IntSet l, IntSet r)

split :: Int -> IntSet -> (IntSet, IntSet)
split w (IntSet m) = case S.split w m of (l, r) -> (IntSet l, IntSet r)

foldr :: (Int -> b -> b) -> b -> IntSet -> b
foldr w x (IntSet m) = S.foldr w x m

foldl :: (b -> Int -> b) -> b -> IntSet -> b
foldl w x (IntSet m) = S.foldl w x m

foldr' :: (Int -> b -> b) -> b -> IntSet -> b
foldr' w x (IntSet m) = S.foldr' w x m

foldl' :: (b -> Int -> b) -> b -> IntSet -> b
foldl' w x (IntSet m) = S.foldl' w x m

toList :: IntSet -> [Int]
toList (IntSet m) = S.toList m

toAscList :: IntSet -> [Int]
toAscList (IntSet m) = S.toAscList m

toDescList :: IntSet -> [Int]
toDescList (IntSet m) = S.toDescList m

elems :: IntSet -> [Int]
elems (IntSet m) = S.elems m

fromList :: [Int] -> IntSet
fromList w = IntSet (S.fromList w)

fromAscList :: [Int] -> IntSet
fromAscList w = IntSet (S.fromAscList w)

fromDistinctAscList :: [Int] -> IntSet
fromDistinctAscList w = IntSet (S.fromDistinctAscList w)

deleteMin :: IntSet -> IntSet
deleteMin (IntSet m) = IntSet (S.deleteMin m)

deleteMax :: IntSet -> IntSet
deleteMax (IntSet m) = IntSet (S.deleteMax m)

minView :: IntSet -> Maybe (Int, IntSet)
minView (IntSet m) = case S.minView m of
  Nothing -> Nothing
  Just (x, t) -> Just (x, IntSet t)

maxView :: IntSet -> Maybe (Int, IntSet)
maxView (IntSet m) = case S.maxView m of
  Nothing -> Nothing
  Just (x, t) -> Just (x, IntSet t)
