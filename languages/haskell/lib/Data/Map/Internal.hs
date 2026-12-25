-- Finite maps as weight-balanced trees (ADR 0049), as in the containers package
-- (Adams' trees with the parameters delta = 3 and ratio = 2). Data.Map and
-- Data.Map.Lazy export the functions of this module, which do not evaluate the values
-- (ADR 0199). Data.Map.Strict.Internal has the ones that do. The algorithms follow
-- containers 0.7; its license is in lib/NOTICE.
module Data.Map.Internal
  ( module Data.Map.Internal
  , Identity (..)
  ) where

import Data.Functor.Identity (Identity (..))
import Prelude hiding (drop, filter, foldl, foldl', foldr, lookup, map, null, splitAt, take, toList)
import qualified GHC.IsList as L
import qualified Prelude as P
import qualified Data.Set.Internal as S

infixl 9 !, !?, \\

type role Map nominal representational
data Map k a = Tip | Bin !Int !k a !(Map k a) !(Map k a)

-- Query ---------------------------------------------------------------------------

size :: Map k a -> Int
size Tip = 0
size (Bin n _ _ _ _) = n

null :: Map k a -> Bool
null Tip = True
null _ = False

lookup :: Ord k => k -> Map k a -> Maybe a
lookup k Tip = prim'seq k Nothing
lookup k (Bin _ k2 x l r) = case compare k k2 of
  LT -> lookup k l
  GT -> lookup k r
  EQ -> Just x

findWithDefault :: Ord k => a -> k -> Map k a -> a
findWithDefault d k m = case lookup k m of
  Nothing -> d
  Just x -> x

member :: Ord k => k -> Map k a -> Bool
member k m = case lookup k m of
  Nothing -> False
  Just _ -> True

notMember :: Ord k => k -> Map k a -> Bool
notMember k m = not (member k m)

(!) :: Ord k => Map k a -> k -> a
(!) m k = case lookup k m of
  Nothing -> error "Map.!: given key is not an element in the map"
  Just x -> x

(!?) :: Ord k => Map k a -> k -> Maybe a
(!?) m k = lookup k m

lookupLT :: Ord k => k -> Map k a -> Maybe (k, a)
lookupLT k0 = go k0 Nothing
  where
    go k best Tip = prim'seq k best
    go k best (Bin _ kx x l r)
      | k <= kx = go k best l
      | otherwise = go k (Just (kx, x)) r

lookupGT :: Ord k => k -> Map k a -> Maybe (k, a)
lookupGT k0 = go k0 Nothing
  where
    go k best Tip = prim'seq k best
    go k best (Bin _ kx x l r)
      | k < kx = go k (Just (kx, x)) l
      | otherwise = go k best r

lookupLE :: Ord k => k -> Map k a -> Maybe (k, a)
lookupLE k0 = go k0 Nothing
  where
    go k best Tip = prim'seq k best
    go k best (Bin _ kx x l r) = case compare k kx of
      LT -> go k best l
      EQ -> Just (kx, x)
      GT -> go k (Just (kx, x)) r

lookupGE :: Ord k => k -> Map k a -> Maybe (k, a)
lookupGE k0 = go k0 Nothing
  where
    go k best Tip = prim'seq k best
    go k best (Bin _ kx x l r) = case compare k kx of
      LT -> go k (Just (kx, x)) l
      EQ -> Just (kx, x)
      GT -> go k best r

-- Construction --------------------------------------------------------------------

empty :: Map k a
empty = Tip

singleton :: k -> a -> Map k a
singleton k x = Bin 1 k x Tip Tip

insert :: Ord k => k -> a -> Map k a -> Map k a
insert k x Tip = singleton k x
insert k x (Bin n k2 y l r) = case compare k k2 of
  LT -> balance k2 y (insert k x l) r
  GT -> balance k2 y l (insert k x r)
  EQ -> Bin n k x l r

-- `insertWith f k new m`: `f new old` when `k` is in `m`.
insertWith :: Ord k => (a -> a -> a) -> k -> a -> Map k a -> Map k a
insertWith f = insertWithKey (\_ x y -> f x y)

insertWithKey :: Ord k => (k -> a -> a -> a) -> k -> a -> Map k a -> Map k a
insertWithKey _ k x Tip = singleton k x
insertWithKey f k x (Bin n k2 y l r) = case compare k k2 of
  LT -> balance k2 y (insertWithKey f k x l) r
  GT -> balance k2 y l (insertWithKey f k x r)
  EQ -> Bin n k (f k x y) l r

insertLookupWithKey :: Ord k => (k -> a -> a -> a) -> k -> a -> Map k a -> (Maybe a, Map k a)
insertLookupWithKey f k x m =
  let m' = insertWithKey f k x m in prim'seq m' (lookup k m, m')

delete :: Ord k => k -> Map k a -> Map k a
delete k Tip = prim'seq k Tip
delete k (Bin _ k2 x l r) = case compare k k2 of
  LT -> balance k2 x (delete k l) r
  GT -> balance k2 x l (delete k r)
  EQ -> glue l r

adjust :: Ord k => (a -> a) -> k -> Map k a -> Map k a
adjust f = adjustWithKey (\_ x -> f x)

adjustWithKey :: Ord k => (k -> a -> a) -> k -> Map k a -> Map k a
adjustWithKey _ k Tip = prim'seq k Tip
adjustWithKey f k (Bin n k2 x l r) = case compare k k2 of
  LT -> Bin n k2 x (adjustWithKey f k l) r
  GT -> Bin n k2 x l (adjustWithKey f k r)
  EQ -> Bin n k2 (f k2 x) l r

update :: Ord k => (a -> Maybe a) -> k -> Map k a -> Map k a
update f = updateWithKey (\_ x -> f x)

updateWithKey :: Ord k => (k -> a -> Maybe a) -> k -> Map k a -> Map k a
updateWithKey _ k Tip = prim'seq k Tip
updateWithKey f k (Bin n k2 x l r) = case compare k k2 of
  LT -> balance k2 x (updateWithKey f k l) r
  GT -> balance k2 x l (updateWithKey f k r)
  EQ -> case f k2 x of
    Just y -> Bin n k2 y l r
    Nothing -> glue l r

-- The value after the update, or the deleted value.
updateLookupWithKey :: Ord k => (k -> a -> Maybe a) -> k -> Map k a -> (Maybe a, Map k a)
updateLookupWithKey _ k Tip = prim'seq k (Nothing, Tip)
updateLookupWithKey f k (Bin n k2 x l r) = case compare k k2 of
  LT -> case updateLookupWithKey f k l of
    (found, l') -> let t = balance k2 x l' r in prim'seq t (found, t)
  GT -> case updateLookupWithKey f k r of
    (found, r') -> let t = balance k2 x l r' in prim'seq t (found, t)
  EQ -> case f k2 x of
    Just y -> (Just y, Bin n k2 y l r)
    Nothing -> let t = glue l r in prim'seq t (Just x, t)

alter :: Ord k => (Maybe a -> Maybe a) -> k -> Map k a -> Map k a
alter f k Tip = prim'seq k (case f Nothing of
  Nothing -> Tip
  Just x -> singleton k x)
alter f k (Bin n k2 x l r) = case compare k k2 of
  LT -> balance k2 x (alter f k l) r
  GT -> balance k2 x l (alter f k r)
  EQ -> case f (Just x) of
    Just y -> Bin n k2 y l r
    Nothing -> glue l r

alterF :: (Functor f, Ord k) => (Maybe a -> f (Maybe a)) -> k -> Map k a -> f (Map k a)
alterF f k m = fmap (\new -> alter (\_ -> new) k m) (f (lookup k m))

-- Combination ---------------------------------------------------------------------

-- Left-biased: the key and the value of the left map are kept for a key in both.
union :: Ord k => Map k a -> Map k a -> Map k a
union t1 Tip = t1
union t1 (Bin _ k x Tip Tip) = if member k t1 then t1 else insert k x t1
union (Bin _ k x Tip Tip) t2 = insert k x t2
union Tip t2 = t2
union (Bin _ k x l1 r1) t2 = case split k t2 of
  (l2, r2) -> link k x (union l1 l2) (union r1 r2)

unions :: (Foldable f, Ord k) => f (Map k a) -> Map k a
unions ts = P.foldl' union empty ts

unionWith :: Ord k => (a -> a -> a) -> Map k a -> Map k a -> Map k a
unionWith f = unionWithKey (\_ x y -> f x y)

unionWithKey :: Ord k => (k -> a -> a -> a) -> Map k a -> Map k a -> Map k a
unionWithKey _ t1 Tip = t1
unionWithKey _ Tip t2 = t2
unionWithKey f (Bin _ k x l1 r1) t2 = case splitLookup k t2 of
  (l2, found, r2) ->
    let y = case found of
          Nothing -> x
          Just x2 -> f k x x2
    in link k y (unionWithKey f l1 l2) (unionWithKey f r1 r2)

unionsWith :: (Foldable f, Ord k) => (a -> a -> a) -> f (Map k a) -> Map k a
unionsWith f ts = P.foldl' (unionWith f) empty ts

difference :: Ord k => Map k a -> Map k b -> Map k a
difference Tip _ = Tip
difference t1 Tip = t1
difference t1 (Bin _ k _ l2 r2) = case split k t1 of
  (l1, r1) -> link2 (difference l1 l2) (difference r1 r2)

(\\) :: Ord k => Map k a -> Map k b -> Map k a
(\\) m1 m2 = difference m1 m2

differenceWith :: Ord k => (a -> b -> Maybe a) -> Map k a -> Map k b -> Map k a
differenceWith _ Tip _ = Tip
differenceWith _ t1 Tip = t1
differenceWith f (Bin _ k x l1 r1) t2 = case splitLookup k t2 of
  (l2, found, r2) ->
    let l = differenceWith f l1 l2
        r = differenceWith f r1 r2
    in case found of
         Nothing -> link k x l r
         Just y -> case f x y of
           Nothing -> link2 l r
           Just z -> link k z l r

withoutKeys :: Ord k => Map k a -> S.Set k -> Map k a
withoutKeys Tip _ = Tip
withoutKeys m S.Tip = m
withoutKeys m (S.Bin _ k ls rs) = case split k m of
  (lm, rm) -> link2 (withoutKeys lm ls) (withoutKeys rm rs)

restrictKeys :: Ord k => Map k a -> S.Set k -> Map k a
restrictKeys Tip _ = Tip
restrictKeys _ S.Tip = Tip
restrictKeys (Bin _ k x l1 r1) s = case S.splitMember k s of
  (l2, found, r2) ->
    let l = restrictKeys l1 l2
        r = restrictKeys r1 r2
    in if found then link k x l r else link2 l r

intersection :: Ord k => Map k a -> Map k b -> Map k a
intersection = intersectionWithKey (\_ x _ -> x)

intersectionWith :: Ord k => (a -> b -> c) -> Map k a -> Map k b -> Map k c
intersectionWith f = intersectionWithKey (\_ x y -> f x y)

intersectionWithKey :: Ord k => (k -> a -> b -> c) -> Map k a -> Map k b -> Map k c
intersectionWithKey _ Tip _ = Tip
intersectionWithKey _ _ Tip = Tip
intersectionWithKey f (Bin _ k x l1 r1) t2 = case splitLookup k t2 of
  (l2, found, r2) ->
    let l = intersectionWithKey f l1 l2
        r = intersectionWithKey f r1 r2
    in case found of
         Just y -> link k (f k x y) l r
         Nothing -> link2 l r

-- `only1` and `only2` must keep the keys of the tree that they get or drop them.
mergeWithKey
  :: Ord k
  => (k -> a -> b -> Maybe c) -> (Map k a -> Map k c) -> (Map k b -> Map k c)
  -> Map k a -> Map k b -> Map k c
mergeWithKey f only1 only2 = go
  where
    go Tip t2 = only2 t2
    go t1 Tip = only1 t1
    go (Bin _ k x l1 r1) t2 = case splitLookup k t2 of
      (l2, found, r2) ->
        let l = go l1 l2
            r = go r1 r2
        in case found of
             Nothing -> case only1 (Bin 1 k x Tip Tip) of
               Tip -> link2 l r
               Bin _ _ z Tip Tip -> link k z l r
               _ -> error "mergeWithKey: Given function only1 does not fulfill required conditions (see documentation)"
             Just y -> case f k x y of
               Nothing -> link2 l r
               Just z -> link k z l r

isSubmapOf :: (Ord k, Eq a) => Map k a -> Map k a -> Bool
isSubmapOf = isSubmapOfBy (==)

isSubmapOfBy :: Ord k => (a -> b -> Bool) -> Map k a -> Map k b -> Bool
isSubmapOfBy f t1 t2 = size t1 <= size t2 && go t1 t2
  where
    go Tip _ = True
    go _ Tip = False
    go (Bin _ k x l r) t = case splitLookup k t of
      (_, Nothing, _) -> False
      (lt, Just y, gt) ->
        f x y && size l <= size lt && size r <= size gt && go l lt && go r gt

-- Traversal -----------------------------------------------------------------------

map :: (a -> b) -> Map k a -> Map k b
map _ Tip = Tip
map f (Bin n k x l r) = Bin n k (f x) (map f l) (map f r)

mapWithKey :: (k -> a -> b) -> Map k a -> Map k b
mapWithKey _ Tip = Tip
mapWithKey f (Bin n k x l r) = Bin n k (f k x) (mapWithKey f l) (mapWithKey f r)

traverseWithKey :: Applicative t => (k -> a -> t b) -> Map k a -> t (Map k b)
traverseWithKey _ Tip = pure Tip
traverseWithKey f (Bin 1 k x _ _) = fmap (\y -> Bin 1 k y Tip Tip) (f k x)
traverseWithKey f (Bin n k x l r) =
  (\l' y r' -> Bin n k y l' r') <$> traverseWithKey f l <*> f k x <*> traverseWithKey f r

mapKeys :: Ord k2 => (k1 -> k2) -> Map k1 a -> Map k2 a
mapKeys f m = fromList (foldrWithKey (\k x xs -> (f k, x) : xs) [] m)

mapKeysWith :: Ord k2 => (a -> a -> a) -> (k1 -> k2) -> Map k1 a -> Map k2 a
mapKeysWith c f m = fromListWith c (foldrWithKey (\k x xs -> (f k, x) : xs) [] m)

foldr :: (a -> b -> b) -> b -> Map k a -> b
foldr f = foldrWithKey (\_ x z -> f x z)

foldl :: (b -> a -> b) -> b -> Map k a -> b
foldl f = foldlWithKey (\z _ x -> f z x)

foldr' :: (a -> b -> b) -> b -> Map k a -> b
foldr' f = foldrWithKey' (\_ x z -> f x z)

foldl' :: (b -> a -> b) -> b -> Map k a -> b
foldl' f = foldlWithKey' (\z _ x -> f z x)

foldrWithKey :: (k -> a -> b -> b) -> b -> Map k a -> b
foldrWithKey _ z Tip = z
foldrWithKey f z (Bin _ k x l r) = foldrWithKey f (f k x (foldrWithKey f z r)) l

foldlWithKey :: (b -> k -> a -> b) -> b -> Map k a -> b
foldlWithKey _ z Tip = z
foldlWithKey f z (Bin _ k x l r) = foldlWithKey f (f (foldlWithKey f z l) k x) r

foldrWithKey' :: (k -> a -> b -> b) -> b -> Map k a -> b
foldrWithKey' _ z Tip = prim'seq z z
foldrWithKey' f z (Bin _ k x l r) =
  let zr = foldrWithKey' f z r
  in prim'seq zr (let zx = f k x zr in prim'seq zx (foldrWithKey' f zx l))

foldlWithKey' :: (b -> k -> a -> b) -> b -> Map k a -> b
foldlWithKey' _ z Tip = prim'seq z z
foldlWithKey' f z (Bin _ k x l r) =
  let zl = foldlWithKey' f z l
  in prim'seq zl (let zx = f zl k x in prim'seq zx (foldlWithKey' f zx r))

foldMapWithKey :: Monoid m => (k -> a -> m) -> Map k a -> m
foldMapWithKey _ Tip = mempty
foldMapWithKey f (Bin 1 k x _ _) = f k x
foldMapWithKey f (Bin _ k x l r) = foldMapWithKey f l <> (f k x <> foldMapWithKey f r)

-- Conversion ----------------------------------------------------------------------

toAscList :: Map k a -> [(k, a)]
toAscList = foldrWithKey (\k x xs -> (k, x) : xs) []

toDescList :: Map k a -> [(k, a)]
toDescList = foldlWithKey (\xs k x -> (k, x) : xs) []

toList :: Map k a -> [(k, a)]
toList = toAscList

assocs :: Map k a -> [(k, a)]
assocs = toAscList

elems :: Map k a -> [a]
elems = foldrWithKey (\_ x xs -> x : xs) []

keys :: Map k a -> [k]
keys = foldrWithKey (\k _ ks -> k : ks) []

keysSet :: Map k a -> S.Set k
keysSet Tip = S.Tip
keysSet (Bin n k _ l r) = S.Bin n k (keysSet l) (keysSet r)

fromSet :: (k -> a) -> S.Set k -> Map k a
fromSet _ S.Tip = Tip
fromSet f (S.Bin n k l r) = Bin n k (f k) (fromSet f l) (fromSet f r)

fromList :: Ord k => [(k, a)] -> Map k a
fromList xs = P.foldl' (\m (k, x) -> insert k x m) Tip xs

fromListWith :: Ord k => (a -> a -> a) -> [(k, a)] -> Map k a
fromListWith f = fromListWithKey (\_ x y -> f x y)

fromListWithKey :: Ord k => (k -> a -> a -> a) -> [(k, a)] -> Map k a
fromListWithKey f xs = P.foldl' (\m (k, x) -> insertWithKey f k x m) Tip xs

fromAscList :: Eq k => [(k, a)] -> Map k a
fromAscList = fromAscListWithKey (\_ x _ -> x)

fromAscListWith :: Eq k => (a -> a -> a) -> [(k, a)] -> Map k a
fromAscListWith f = fromAscListWithKey (\_ x y -> f x y)

fromAscListWithKey :: Eq k => (k -> a -> a -> a) -> [(k, a)] -> Map k a
fromAscListWithKey f xs = fromDistinctAscList (combineEq xs)
  where
    combineEq ((k1, x1) : (k2, x2) : rest)
      | k1 == k2 = combineEq ((k2, f k2 x2 x1) : rest)
      | otherwise = (k1, x1) : combineEq ((k2, x2) : rest)
    combineEq ys = ys

-- Trees to the left of the next key, smaller ones first, each with the key after it.
data Stack k a = Nada | Push !k a !(Map k a) !(Stack k a)

fromDistinctAscList :: [(k, a)] -> Map k a
fromDistinctAscList = go Nada
  where
    go stk [] = linkStack Tip stk
    go stk ((k, x) : rest) = pushed (pushTop (singleton k x) stk) rest
    pushed (t, stk) [] = linkStack t stk
    pushed (t, stk) ((k, x) : rest) = go (Push k x t stk) rest

pushTop :: Map k a -> Stack k a -> (Map k a, Stack k a)
pushTop r (Push k x l stk) | size r == size l = pushTop (bin k x l r) stk
pushTop t stk = prim'seq t (t, stk)

linkStack :: Map k a -> Stack k a -> Map k a
linkStack r Nada = r
linkStack r (Push k x l stk) = linkStack (link k x l r) stk

-- Filter --------------------------------------------------------------------------

filter :: (a -> Bool) -> Map k a -> Map k a
filter p = filterWithKey (\_ x -> p x)

filterWithKey :: (k -> a -> Bool) -> Map k a -> Map k a
filterWithKey _ Tip = Tip
filterWithKey p (Bin _ k x l r) =
  let l' = filterWithKey p l
      r' = filterWithKey p r
  in if p k x then link k x l' r' else link2 l' r'

partition :: (a -> Bool) -> Map k a -> (Map k a, Map k a)
partition p = partitionWithKey (\_ x -> p x)

partitionWithKey :: (k -> a -> Bool) -> Map k a -> (Map k a, Map k a)
partitionWithKey p = mapEitherWithKey (\k x -> if p k x then Left x else Right x)

mapMaybe :: (a -> Maybe b) -> Map k a -> Map k b
mapMaybe f = mapMaybeWithKey (\_ x -> f x)

mapMaybeWithKey :: (k -> a -> Maybe b) -> Map k a -> Map k b
mapMaybeWithKey _ Tip = Tip
mapMaybeWithKey f (Bin _ k x l r) = case f k x of
  Just y -> link k y (mapMaybeWithKey f l) (mapMaybeWithKey f r)
  Nothing -> link2 (mapMaybeWithKey f l) (mapMaybeWithKey f r)

mapEither :: (a -> Either b c) -> Map k a -> (Map k b, Map k c)
mapEither f = mapEitherWithKey (\_ x -> f x)

mapEitherWithKey :: (k -> a -> Either b c) -> Map k a -> (Map k b, Map k c)
mapEitherWithKey _ Tip = (Tip, Tip)
mapEitherWithKey f (Bin _ k x l r) = case mapEitherWithKey f l of
  (l1, l2) -> case mapEitherWithKey f r of
    (r1, r2) -> case f k x of
      Left y -> pair (link k y l1 r1) (link2 l2 r2)
      Right z -> pair (link2 l1 r1) (link k z l2 r2)

takeWhileAntitone :: (k -> Bool) -> Map k a -> Map k a
takeWhileAntitone p m = case spanAntitone p m of (l, _) -> l

dropWhileAntitone :: (k -> Bool) -> Map k a -> Map k a
dropWhileAntitone p m = case spanAntitone p m of (_, r) -> r

spanAntitone :: (k -> Bool) -> Map k a -> (Map k a, Map k a)
spanAntitone _ Tip = (Tip, Tip)
spanAntitone p (Bin _ k x l r)
  | p k = case spanAntitone p r of (rl, rr) -> pair (link k x l rl) rr
  | otherwise = case spanAntitone p l of (ll, lr) -> pair ll (link k x lr r)

split :: Ord k => k -> Map k a -> (Map k a, Map k a)
split k m = case splitLookup k m of (l, _, r) -> (l, r)

splitLookup :: Ord k => k -> Map k a -> (Map k a, Maybe a, Map k a)
splitLookup k Tip = prim'seq k (Tip, Nothing, Tip)
splitLookup k (Bin _ kx x l r) = case compare k kx of
  LT -> case splitLookup k l of
    (lt, found, gt) -> let gt' = link kx x gt r in prim'seq gt' (lt, found, gt')
  GT -> case splitLookup k r of
    (lt, found, gt) -> let lt' = link kx x l lt in prim'seq lt' (lt', found, gt)
  EQ -> (l, Just x, r)

pair :: a -> b -> (a, b)
pair a b = prim'seq a (prim'seq b (a, b))

-- Indexed -------------------------------------------------------------------------

elemAt :: Int -> Map k a -> (k, a)
elemAt i Tip = prim'seq i (error "Map.elemAt: index out of range")
elemAt i (Bin _ k x l r) = case compare i (size l) of
  LT -> elemAt i l
  GT -> elemAt (i - size l - 1) r
  EQ -> (k, x)

lookupIndex :: Ord k => k -> Map k a -> Maybe Int
lookupIndex k0 = go 0 k0
  where
    go i k Tip = prim'seq k Nothing
    go i k (Bin _ kx _ l r) = case compare k kx of
      LT -> go i k l
      GT -> let j = i + size l + 1 in prim'seq j (go j k r)
      EQ -> let j = i + size l in prim'seq j (Just j)

findIndex :: Ord k => k -> Map k a -> Int
findIndex k m = case lookupIndex k m of
  Just i -> i
  Nothing -> error "Map.findIndex: element is not in the map"

take :: Int -> Map k a -> Map k a
take i m = case splitAt i m of (l, _) -> l

drop :: Int -> Map k a -> Map k a
drop i m = case splitAt i m of (_, r) -> r

splitAt :: Int -> Map k a -> (Map k a, Map k a)
splitAt i m
  | i <= 0 = prim'seq m (Tip, m)
  | i >= size m = (m, Tip)
splitAt _ Tip = (Tip, Tip)
splitAt i (Bin _ k x l r) = case compare i (size l) of
  LT -> case splitAt i l of (ll, lr) -> pair ll (link k x lr r)
  GT -> case splitAt (i - size l - 1) r of (rl, rr) -> pair (link k x l rl) rr
  EQ -> pair l (insertMin k x r)

-- Minimum and maximum -------------------------------------------------------------

lookupMin :: Map k a -> Maybe (k, a)
lookupMin Tip = Nothing
lookupMin (Bin _ k x Tip _) = Just (k, x)
lookupMin (Bin _ _ _ l _) = lookupMin l

lookupMax :: Map k a -> Maybe (k, a)
lookupMax Tip = Nothing
lookupMax (Bin _ k x _ Tip) = Just (k, x)
lookupMax (Bin _ _ _ _ r) = lookupMax r

findMin :: Map k a -> (k, a)
findMin m = case lookupMin m of
  Just r -> r
  Nothing -> error "Map.findMin: empty map has no minimal element"

findMax :: Map k a -> (k, a)
findMax m = case lookupMax m of
  Just r -> r
  Nothing -> error "Map.findMax: empty map has no maximal element"

deleteMin :: Map k a -> Map k a
deleteMin Tip = Tip
deleteMin (Bin _ _ _ Tip r) = r
deleteMin (Bin _ k x l r) = balance k x (deleteMin l) r

deleteMax :: Map k a -> Map k a
deleteMax Tip = Tip
deleteMax (Bin _ _ _ l Tip) = l
deleteMax (Bin _ k x l r) = balance k x l (deleteMax r)

minViewWithKey :: Map k a -> Maybe ((k, a), Map k a)
minViewWithKey Tip = Nothing
minViewWithKey (Bin _ k x l r) = case minViewSure k x l r of
  (km, xm, t) -> Just ((km, xm), t)

maxViewWithKey :: Map k a -> Maybe ((k, a), Map k a)
maxViewWithKey Tip = Nothing
maxViewWithKey (Bin _ k x l r) = case maxViewSure k x l r of
  (km, xm, t) -> Just ((km, xm), t)

minView :: Map k a -> Maybe (a, Map k a)
minView m = case minViewWithKey m of
  Nothing -> Nothing
  Just ((_, x), t) -> Just (x, t)

maxView :: Map k a -> Maybe (a, Map k a)
maxView m = case maxViewWithKey m of
  Nothing -> Nothing
  Just ((_, x), t) -> Just (x, t)

-- Instances -----------------------------------------------------------------------

instance (Eq k, Eq a) => Eq (Map k a) where
  a == b = size a == size b && toAscList a == toAscList b

instance (Ord k, Ord a) => Ord (Map k a) where
  compare a b = compare (toAscList a) (toAscList b)

instance (Show k, Show a) => Show (Map k a) where
  showsPrec d m = showParen (d > 10) (showString "fromList " . shows (toAscList m))

instance Ord k => Semigroup (Map k a) where
  (<>) = union

instance Ord k => Monoid (Map k a) where
  mempty = Tip
  mconcat = unions

-- Lazy also for a map of Data.Map.Strict, as in containers.
instance Functor (Map k) where
  fmap f m = map f m

instance Ord k => L.IsList (Map k a) where
  type Item (Map k a) = (k, a)
  fromList = fromList
  toList = toList

instance Foldable (Map k) where
  foldMap f m = foldMapWithKey (\_ x -> f x) m
  foldr f z m = foldrWithKey (\_ x r -> f x r) z m
  foldl f z m = foldlWithKey (\r _ x -> f r x) z m
  foldl' f z m = foldlWithKey' (\r _ x -> f r x) z m
  toList = elems
  null m = size m == 0
  length = size

instance Traversable (Map k) where
  traverse f m = traverseWithKey (\_ x -> f x) m

-- Balancing -----------------------------------------------------------------------

-- Whether the keys ascend, the tree is balanced and the sizes are right.
valid :: Ord k => Map k a -> Bool
valid m = ordered (keys m) && balanced m && sized m
  where
    -- `&&` would not make the recursion a tail call on wasm.
    ordered (a : b : rest) = if a < b then ordered (b : rest) else False
    ordered _ = True
    balanced Tip = True
    balanced (Bin _ _ _ l r) =
      (size l + size r <= 1 || (size l <= 3 * size r && size r <= 3 * size l))
        && balanced l
        && balanced r
    sized Tip = True
    sized (Bin n _ _ l r) = n == size l + size r + 1 && sized l && sized r

glue :: Map k a -> Map k a -> Map k a
glue Tip r = r
glue l Tip = l
glue l@(Bin sl kl xl ll lr) r@(Bin sr kr xr rl rr) =
  if sl > sr
    then case maxViewSure kl xl ll lr of (k, x, l') -> balance k x l' r
    else case minViewSure kr xr rl rr of (k, x, r') -> balance k x l r'

insertMin :: k -> a -> Map k a -> Map k a
insertMin k x Tip = Bin 1 k x Tip Tip
insertMin k x (Bin _ ky y l r) = balance ky y (insertMin k x l) r

insertMax :: k -> a -> Map k a -> Map k a
insertMax k x Tip = Bin 1 k x Tip Tip
insertMax k x (Bin _ ky y l r) = balance ky y l (insertMax k x r)

link :: k -> a -> Map k a -> Map k a -> Map k a
link k x Tip r = insertMin k x r
link k x l Tip = insertMax k x l
link k x l@(Bin sl kl xl ll lr) r@(Bin sr kr xr rl rr)
  | 3 * sl < sr = balance kr xr (link k x l rl) rr
  | 3 * sr < sl = balance kl xl ll (link k x lr r)
  | otherwise = bin k x l r

link2 :: Map k a -> Map k a -> Map k a
link2 Tip r = r
link2 l Tip = l
link2 l@(Bin sl kl xl ll lr) r@(Bin sr kr xr rl rr)
  | 3 * sl < sr = balance kr xr (link2 l rl) rr
  | 3 * sr < sl = balance kl xl ll (link2 lr r)
  | otherwise = glue l r

minViewSure :: k -> a -> Map k a -> Map k a -> (k, a, Map k a)
minViewSure k x Tip r = (k, x, r)
minViewSure k x (Bin _ kl xl ll lr) r = case minViewSure kl xl ll lr of
  (km, xm, l') -> let t = balance k x l' r in prim'seq t (km, xm, t)

maxViewSure :: k -> a -> Map k a -> Map k a -> (k, a, Map k a)
maxViewSure k x l Tip = (k, x, l)
maxViewSure k x l (Bin _ kr xr rl rr) = case maxViewSure kr xr rl rr of
  (km, xm, r') -> let t = balance k x l r' in prim'seq t (km, xm, t)

bin :: k -> a -> Map k a -> Map k a -> Map k a
bin k x l r = Bin (size l + size r + 1) k x l r

balance :: k -> a -> Map k a -> Map k a -> Map k a
balance k x l r
  | sl + sr <= 1 = Bin (sl + sr + 1) k x l r
  | sr > 3 * sl = rotateL k x l r
  | sl > 3 * sr = rotateR k x l r
  | otherwise = Bin (sl + sr + 1) k x l r
  where
    sl = size l
    sr = size r

rotateL :: k -> a -> Map k a -> Map k a -> Map k a
rotateL k x l r = case r of
  Bin _ _ _ ly ry | size ly < 2 * size ry -> singleL k x l r
  _ -> doubleL k x l r

rotateR :: k -> a -> Map k a -> Map k a -> Map k a
rotateR k x l r = case l of
  Bin _ _ _ ly ry | size ry < 2 * size ly -> singleR k x l r
  _ -> doubleR k x l r

singleL :: k -> a -> Map k a -> Map k a -> Map k a
singleL k1 x1 t1 (Bin _ k2 x2 t2 t3) = bin k2 x2 (bin k1 x1 t1 t2) t3
singleL k1 x1 t1 Tip = bin k1 x1 t1 Tip

singleR :: k -> a -> Map k a -> Map k a -> Map k a
singleR k1 x1 (Bin _ k2 x2 t1 t2) t3 = bin k2 x2 t1 (bin k1 x1 t2 t3)
singleR k1 x1 Tip t3 = bin k1 x1 Tip t3

doubleL :: k -> a -> Map k a -> Map k a -> Map k a
doubleL k1 x1 t1 (Bin _ k2 x2 (Bin _ k3 x3 t2 t3) t4) = bin k3 x3 (bin k1 x1 t1 t2) (bin k2 x2 t3 t4)
doubleL k1 x1 t1 t2 = singleL k1 x1 t1 t2

doubleR :: k -> a -> Map k a -> Map k a -> Map k a
doubleR k1 x1 (Bin _ k2 x2 t1 (Bin _ k3 x3 t2 t3)) t4 = bin k3 x3 (bin k2 x2 t1 t2) (bin k1 x1 t3 t4)
doubleR k1 x1 t1 t2 = singleR k1 x1 t1 t2
