-- Maps from Int keys, on the weight-balanced trees of Data.Map.Internal (ADR 0049).
-- Data.IntMap and Data.IntMap.Lazy export the functions of this module, which do not
-- evaluate the values (ADR 0199).
module Data.IntMap.Internal where

import Prelude hiding (filter, foldl, foldl', foldr, lookup, map, null, toList)
import qualified Prelude as P
import Data.IntSet.Internal (IntSet (..))
import qualified Data.Map.Internal as M

infixl 9 !, !?, \\

-- Not a `newtype`, whose construction would not evaluate the tree: the frontend keeps the
-- constructor of a `newtype`.
data IntMap a = IntMap !(M.Map Int a)

(!) :: IntMap a -> Int -> a
(!) (IntMap m) k = case M.lookup k m of
  Just x -> x
  Nothing -> error ("IntMap.!: key " ++ show k ++ " is not an element of the map")

(!?) :: IntMap a -> Int -> Maybe a
(!?) (IntMap m) k = M.lookup k m

(\\) :: IntMap a -> IntMap b -> IntMap a
(\\) = difference

findMin :: IntMap a -> (Int, a)
findMin m = case lookupMin m of
  Just r -> r
  Nothing -> error "findMin: empty map has no minimal element"

findMax :: IntMap a -> (Int, a)
findMax m = case lookupMax m of
  Just r -> r
  Nothing -> error "findMax: empty map has no maximal element"

empty :: IntMap a
empty = IntMap M.empty

unions :: Foldable f => f (IntMap a) -> IntMap a
unions ts = P.foldl' union empty ts

keysSet :: IntMap a -> IntSet
keysSet (IntMap m) = IntSet (M.keysSet m)

size :: IntMap a -> Int
size (IntMap m) = M.size m

null :: IntMap a -> Bool
null (IntMap m) = M.null m

lookup :: Int -> IntMap a -> Maybe a
lookup w (IntMap m) = M.lookup w m

findWithDefault :: a -> Int -> IntMap a -> a
findWithDefault w x (IntMap m) = M.findWithDefault w x m

member :: Int -> IntMap a -> Bool
member w (IntMap m) = M.member w m

notMember :: Int -> IntMap a -> Bool
notMember w (IntMap m) = M.notMember w m

lookupLT :: Int -> IntMap a -> Maybe (Int, a)
lookupLT w (IntMap m) = M.lookupLT w m

lookupGT :: Int -> IntMap a -> Maybe (Int, a)
lookupGT w (IntMap m) = M.lookupGT w m

lookupLE :: Int -> IntMap a -> Maybe (Int, a)
lookupLE w (IntMap m) = M.lookupLE w m

lookupGE :: Int -> IntMap a -> Maybe (Int, a)
lookupGE w (IntMap m) = M.lookupGE w m

delete :: Int -> IntMap a -> IntMap a
delete w (IntMap m) = IntMap (M.delete w m)

union :: IntMap a -> IntMap a -> IntMap a
union (IntMap m0) (IntMap m1) = IntMap (M.union m0 m1)

difference :: IntMap a -> IntMap b -> IntMap a
difference (IntMap m0) (IntMap m1) = IntMap (M.difference m0 m1)

intersection :: IntMap a -> IntMap b -> IntMap a
intersection (IntMap m0) (IntMap m1) = IntMap (M.intersection m0 m1)

foldr :: (a -> b -> b) -> b -> IntMap a -> b
foldr w x (IntMap m) = M.foldr w x m

foldl :: (b -> a -> b) -> b -> IntMap a -> b
foldl w x (IntMap m) = M.foldl w x m

foldr' :: (a -> b -> b) -> b -> IntMap a -> b
foldr' w x (IntMap m) = M.foldr' w x m

foldl' :: (b -> a -> b) -> b -> IntMap a -> b
foldl' w x (IntMap m) = M.foldl' w x m

foldrWithKey :: (Int -> a -> b -> b) -> b -> IntMap a -> b
foldrWithKey w x (IntMap m) = M.foldrWithKey w x m

foldlWithKey :: (b -> Int -> a -> b) -> b -> IntMap a -> b
foldlWithKey w x (IntMap m) = M.foldlWithKey w x m

foldrWithKey' :: (Int -> a -> b -> b) -> b -> IntMap a -> b
foldrWithKey' w x (IntMap m) = M.foldrWithKey' w x m

foldlWithKey' :: (b -> Int -> a -> b) -> b -> IntMap a -> b
foldlWithKey' w x (IntMap m) = M.foldlWithKey' w x m

toList :: IntMap a -> [(Int, a)]
toList (IntMap m) = M.toList m

toAscList :: IntMap a -> [(Int, a)]
toAscList (IntMap m) = M.toAscList m

toDescList :: IntMap a -> [(Int, a)]
toDescList (IntMap m) = M.toDescList m

assocs :: IntMap a -> [(Int, a)]
assocs (IntMap m) = M.assocs m

elems :: IntMap a -> [a]
elems (IntMap m) = M.elems m

keys :: IntMap a -> [Int]
keys (IntMap m) = M.keys m

filter :: (a -> Bool) -> IntMap a -> IntMap a
filter w (IntMap m) = IntMap (M.filter w m)

filterWithKey :: (Int -> a -> Bool) -> IntMap a -> IntMap a
filterWithKey w (IntMap m) = IntMap (M.filterWithKey w m)

partition :: (a -> Bool) -> IntMap a -> (IntMap a, IntMap a)
partition w (IntMap m) = case M.partition w m of (l, r) -> (IntMap l, IntMap r)

split :: Int -> IntMap a -> (IntMap a, IntMap a)
split w (IntMap m) = case M.split w m of (l, r) -> (IntMap l, IntMap r)

lookupMin :: IntMap a -> Maybe (Int, a)
lookupMin (IntMap m) = M.lookupMin m

lookupMax :: IntMap a -> Maybe (Int, a)
lookupMax (IntMap m) = M.lookupMax m

deleteMin :: IntMap a -> IntMap a
deleteMin (IntMap m) = IntMap (M.deleteMin m)

deleteMax :: IntMap a -> IntMap a
deleteMax (IntMap m) = IntMap (M.deleteMax m)

minViewWithKey :: IntMap a -> Maybe ((Int, a), IntMap a)
minViewWithKey (IntMap m) = case M.minViewWithKey m of
  Nothing -> Nothing
  Just (x, t) -> Just (x, IntMap t)

maxViewWithKey :: IntMap a -> Maybe ((Int, a), IntMap a)
maxViewWithKey (IntMap m) = case M.maxViewWithKey m of
  Nothing -> Nothing
  Just (x, t) -> Just (x, IntMap t)

minView :: IntMap a -> Maybe (a, IntMap a)
minView (IntMap m) = case M.minView m of
  Nothing -> Nothing
  Just (x, t) -> Just (x, IntMap t)

maxView :: IntMap a -> Maybe (a, IntMap a)
maxView (IntMap m) = case M.maxView m of
  Nothing -> Nothing
  Just (x, t) -> Just (x, IntMap t)

singleton :: Int -> a -> IntMap a
singleton w x = IntMap (M.singleton w x)

insert :: Int -> a -> IntMap a -> IntMap a
insert w x (IntMap m) = IntMap (M.insert w x m)

insertWith :: (a -> a -> a) -> Int -> a -> IntMap a -> IntMap a
insertWith w x y (IntMap m) = IntMap (M.insertWith w x y m)

insertWithKey :: (Int -> a -> a -> a) -> Int -> a -> IntMap a -> IntMap a
insertWithKey w x y (IntMap m) = IntMap (M.insertWithKey w x y m)

adjust :: (a -> a) -> Int -> IntMap a -> IntMap a
adjust w x (IntMap m) = IntMap (M.adjust w x m)

update :: (a -> Maybe a) -> Int -> IntMap a -> IntMap a
update w x (IntMap m) = IntMap (M.update w x m)

alter :: (Maybe a -> Maybe a) -> Int -> IntMap a -> IntMap a
alter w x (IntMap m) = IntMap (M.alter w x m)

unionWith :: (a -> a -> a) -> IntMap a -> IntMap a -> IntMap a
unionWith w (IntMap m1) (IntMap m2) = IntMap (M.unionWith w m1 m2)

intersectionWith :: (a -> b -> c) -> IntMap a -> IntMap b -> IntMap c
intersectionWith w (IntMap m1) (IntMap m2) = IntMap (M.intersectionWith w m1 m2)

map :: (a -> b) -> IntMap a -> IntMap b
map w (IntMap m) = IntMap (M.map w m)

mapWithKey :: (Int -> a -> b) -> IntMap a -> IntMap b
mapWithKey w (IntMap m) = IntMap (M.mapWithKey w m)

mapMaybe :: (a -> Maybe b) -> IntMap a -> IntMap b
mapMaybe w (IntMap m) = IntMap (M.mapMaybe w m)

fromList :: [(Int, a)] -> IntMap a
fromList w = IntMap (M.fromList w)

fromListWith :: (a -> a -> a) -> [(Int, a)] -> IntMap a
fromListWith w x = IntMap (M.fromListWith w x)

fromAscList :: [(Int, a)] -> IntMap a
fromAscList w = IntMap (M.fromAscList w)

fromDistinctAscList :: [(Int, a)] -> IntMap a
fromDistinctAscList w = IntMap (M.fromDistinctAscList w)

unionsWith :: Foldable f => (a -> a -> a) -> f (IntMap a) -> IntMap a
unionsWith f ts = P.foldl' (unionWith f) empty ts

fromSet :: (Int -> a) -> IntSet -> IntMap a
fromSet f (IntSet s) = IntMap (M.fromSet f s)

instance Eq a => Eq (IntMap a) where
  IntMap a == IntMap b = a == b

instance Ord a => Ord (IntMap a) where
  compare (IntMap a) (IntMap b) = compare a b

instance Show a => Show (IntMap a) where
  showsPrec d (IntMap m) = showsPrec d m

instance Semigroup (IntMap a) where
  (<>) = union

instance Monoid (IntMap a) where
  mempty = empty
  mconcat = unions

-- Lazy also for a map of Data.IntMap.Strict, as in containers.
instance Functor IntMap where
  fmap f (IntMap m) = IntMap (fmap f m)

instance Foldable IntMap where
  foldMap f (IntMap m) = foldMap f m
  foldr f z m = foldr f z m
  foldl f z m = foldl f z m
  foldl' f z m = foldl' f z m
  toList = elems
  null = null
  length = size

instance Traversable IntMap where
  traverse f (IntMap m) = fmap IntMap (traverse f m)
