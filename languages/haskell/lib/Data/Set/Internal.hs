-- Sets as weight-balanced trees (ADR 0049), with the balancing of Data.Map.Internal.
-- Data.Set and Data.IntSet export the functions that the ADR lists.
module Data.Set.Internal
  ( Set (..)
  , size
  , empty
  , singleton
  , insert
  , member
  , notMember
  , delete
  , null
  , union
  , unions
  , intersection
  , difference
  , disjoint
  , map
  , filter
  , toAscList
  , toList
  , elems
  , fromList
  , foldl'
  , bin
  ) where

import Prelude hiding (null, foldl', map, filter, toList)
import qualified Prelude as P

data Set a = Tip | Bin Int a (Set a) (Set a)

size :: Set a -> Int
size Tip = 0
size (Bin n _ _ _) = n

empty :: Set a
empty = Tip

singleton :: a -> Set a
singleton x = Bin 1 x Tip Tip

null :: Set a -> Bool
null Tip = True
null _ = False

insert :: Ord a => a -> Set a -> Set a
insert x Tip = singleton x
insert x (Bin n y l r) = case compare x y of
  LT -> balance y (insert x l) r
  GT -> balance y l (insert x r)
  EQ -> Bin n x l r

member :: Ord a => a -> Set a -> Bool
member _ Tip = False
member x (Bin _ y l r) = case compare x y of
  LT -> member x l
  GT -> member x r
  EQ -> True

delete :: Ord a => a -> Set a -> Set a
delete _ Tip = Tip
delete x (Bin _ y l r) = case compare x y of
  LT -> balance y (delete x l) r
  GT -> balance y l (delete x r)
  EQ -> glue l r

-- Left-biased: the element of the left set is kept for an element in both.
union :: Ord a => Set a -> Set a -> Set a
union l r = foldl' (\s x -> if member x s then s else insert x s) l r

notMember :: Ord a => a -> Set a -> Bool
notMember x s = not (member x s)

unions :: Ord a => [Set a] -> Set a
unions = P.foldl' union empty

intersection :: Ord a => Set a -> Set a -> Set a
intersection a b = fromList (P.filter (\x -> member x b) (toAscList a))

difference :: Ord a => Set a -> Set a -> Set a
difference a b = fromList (P.filter (\x -> notMember x b) (toAscList a))

disjoint :: Ord a => Set a -> Set a -> Bool
disjoint Tip _ = True
disjoint _ Tip = True
disjoint a b
  | size a <= size b = go a b
  | otherwise = go b a
  where
    go Tip _ = True
    go (Bin _ x l r) t = not (member x t) && go l t && go r t

map :: Ord b => (a -> b) -> Set a -> Set b
map f s = fromList (P.map f (toAscList s))

filter :: Ord a => (a -> Bool) -> Set a -> Set a
filter p s = fromList (P.filter p (toAscList s))

toList :: Set a -> [a]
toList = toAscList

elems :: Set a -> [a]
elems = toAscList

toAscList :: Set a -> [a]
toAscList s = go s []
  where
    go Tip acc = acc
    go (Bin _ x l r) acc = go l (x : go r acc)

fromList :: Ord a => [a] -> Set a
fromList xs = fromListInto Tip xs

fromListInto :: Ord a => Set a -> [a] -> Set a
fromListInto s [] = s
fromListInto s (x:xs) = let s' = insert x s in prim'seq s' (fromListInto s' xs)

foldl' :: (b -> a -> b) -> b -> Set a -> b
foldl' _ z Tip = z
foldl' f z (Bin _ x l r) =
  let zl = foldl' f z l
      zx = f zl x
  in prim'seq zl (prim'seq zx (foldl' f zx r))

instance Eq a => Eq (Set a) where
  a == b = size a == size b && toAscList a == toAscList b

instance Ord a => Ord (Set a) where
  compare a b = compare (toAscList a) (toAscList b)

instance Show a => Show (Set a) where
  showsPrec d s = showParen (d > 10) (showString "fromList " . shows (toAscList s))

-- Balancing -----------------------------------------------------------------------

glue :: Set a -> Set a -> Set a
glue Tip r = r
glue l Tip = l
glue l r =
  if size l > size r
    then case maxView l of (x, l') -> balance x l' r
    else case minView r of (x, r') -> balance x l r'

minView :: Set a -> (a, Set a)
minView (Bin _ x Tip r) = (x, r)
minView (Bin _ x l r) = case minView l of (m, l') -> (m, balance x l' r)
minView Tip = error "Data.Set.minView: empty set"

maxView :: Set a -> (a, Set a)
maxView (Bin _ x l Tip) = (x, l)
maxView (Bin _ x l r) = case maxView r of (m, r') -> (m, balance x l r')
maxView Tip = error "Data.Set.maxView: empty set"

bin :: a -> Set a -> Set a -> Set a
bin x l r = Bin (size l + size r + 1) x l r

balance :: a -> Set a -> Set a -> Set a
balance x l r
  | sl + sr <= 1 = Bin (sl + sr + 1) x l r
  | sr > 3 * sl = rotateL x l r
  | sl > 3 * sr = rotateR x l r
  | otherwise = Bin (sl + sr + 1) x l r
  where
    sl = size l
    sr = size r

rotateL :: a -> Set a -> Set a -> Set a
rotateL x l r = case r of
  Bin _ _ ly ry | size ly < 2 * size ry -> singleL x l r
  _ -> doubleL x l r

rotateR :: a -> Set a -> Set a -> Set a
rotateR x l r = case l of
  Bin _ _ ly ry | size ry < 2 * size ly -> singleR x l r
  _ -> doubleR x l r

singleL :: a -> Set a -> Set a -> Set a
singleL x1 t1 (Bin _ x2 t2 t3) = bin x2 (bin x1 t1 t2) t3
singleL x1 t1 Tip = bin x1 t1 Tip

singleR :: a -> Set a -> Set a -> Set a
singleR x1 (Bin _ x2 t1 t2) t3 = bin x2 t1 (bin x1 t2 t3)
singleR x1 Tip t3 = bin x1 Tip t3

doubleL :: a -> Set a -> Set a -> Set a
doubleL x1 t1 (Bin _ x2 (Bin _ x3 t2 t3) t4) = bin x3 (bin x1 t1 t2) (bin x2 t3 t4)
doubleL x1 t1 t2 = singleL x1 t1 t2

doubleR :: a -> Set a -> Set a -> Set a
doubleR x1 (Bin _ x2 t1 (Bin _ x3 t2 t3)) t4 = bin x3 (bin x2 t1 t2) (bin x1 t3 t4)
doubleR x1 t1 t2 = singleR x1 t1 t2
