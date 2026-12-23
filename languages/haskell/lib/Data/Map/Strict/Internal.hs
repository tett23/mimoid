-- The functions of Data.Map.Strict that evaluate the values to weak head normal form
-- before they store them (ADR 0199). The other functions are those of Data.Map.Internal,
-- on the same type. The algorithms follow containers 0.7; its license is in lib/NOTICE.
module Data.Map.Strict.Internal where

import Prelude hiding (lookup, map)
import qualified Prelude as P
import Data.Map.Internal
  ( Map (..), Stack (..), balance, foldrWithKey, glue, link, link2, linkStack, lookup
  , pair, pushTop, splitLookup )
import qualified Data.Set.Internal as S

singleton :: k -> a -> Map k a
singleton k x = prim'seq x (Bin 1 k x Tip Tip)

insert :: Ord k => k -> a -> Map k a -> Map k a
insert k x Tip = singleton k x
insert k x (Bin n k2 y l r) = case compare k k2 of
  LT -> balance k2 y (insert k x l) r
  GT -> balance k2 y l (insert k x r)
  EQ -> prim'seq x (Bin n k x l r)

insertWith :: Ord k => (a -> a -> a) -> k -> a -> Map k a -> Map k a
insertWith _ k x Tip = singleton k x
insertWith f k x (Bin n k2 y l r) = case compare k k2 of
  LT -> balance k2 y (insertWith f k x l) r
  GT -> balance k2 y l (insertWith f k x r)
  EQ -> let v = f x y in prim'seq v (Bin n k v l r)

insertWithKey :: Ord k => (k -> a -> a -> a) -> k -> a -> Map k a -> Map k a
insertWithKey f k x m = insertWith (f k) k x m

-- Keeps the key of the map, and calls `f` with the value of the map first.
insertWithKeyR :: Ord k => (k -> a -> a -> a) -> k -> a -> Map k a -> Map k a
insertWithKeyR _ k x Tip = singleton k x
insertWithKeyR f k x (Bin n k2 y l r) = case compare k k2 of
  LT -> balance k2 y (insertWithKeyR f k x l) r
  GT -> balance k2 y l (insertWithKeyR f k x r)
  EQ -> let v = f k2 y x in prim'seq v (Bin n k2 v l r)

insertLookupWithKey :: Ord k => (k -> a -> a -> a) -> k -> a -> Map k a -> (Maybe a, Map k a)
insertLookupWithKey f k x m =
  let m' = insertWithKey f k x m in prim'seq m' (lookup k m, m')

adjust :: Ord k => (a -> a) -> k -> Map k a -> Map k a
adjust f = adjustWithKey (\_ x -> f x)

adjustWithKey :: Ord k => (k -> a -> a) -> k -> Map k a -> Map k a
adjustWithKey _ k Tip = prim'seq k Tip
adjustWithKey f k (Bin n k2 x l r) = case compare k k2 of
  LT -> Bin n k2 x (adjustWithKey f k l) r
  GT -> Bin n k2 x l (adjustWithKey f k r)
  EQ -> let v = f k2 x in prim'seq v (Bin n k2 v l r)

update :: Ord k => (a -> Maybe a) -> k -> Map k a -> Map k a
update f = updateWithKey (\_ x -> f x)

updateWithKey :: Ord k => (k -> a -> Maybe a) -> k -> Map k a -> Map k a
updateWithKey _ k Tip = prim'seq k Tip
updateWithKey f k (Bin n k2 x l r) = case compare k k2 of
  LT -> balance k2 x (updateWithKey f k l) r
  GT -> balance k2 x l (updateWithKey f k r)
  EQ -> case f k2 x of
    Just y -> prim'seq y (Bin n k2 y l r)
    Nothing -> glue l r

updateLookupWithKey :: Ord k => (k -> a -> Maybe a) -> k -> Map k a -> (Maybe a, Map k a)
updateLookupWithKey _ k Tip = prim'seq k (Nothing, Tip)
updateLookupWithKey f k (Bin n k2 x l r) = case compare k k2 of
  LT -> case updateLookupWithKey f k l of
    (found, l') -> let t = balance k2 x l' r in prim'seq t (found, t)
  GT -> case updateLookupWithKey f k r of
    (found, r') -> let t = balance k2 x l r' in prim'seq t (found, t)
  EQ -> case f k2 x of
    Just y -> prim'seq y (Just y, Bin n k2 y l r)
    Nothing -> let t = glue l r in prim'seq t (Just x, t)

alter :: Ord k => (Maybe a -> Maybe a) -> k -> Map k a -> Map k a
alter f k Tip = prim'seq k (case f Nothing of
  Nothing -> Tip
  Just x -> singleton k x)
alter f k (Bin n k2 x l r) = case compare k k2 of
  LT -> balance k2 x (alter f k l) r
  GT -> balance k2 x l (alter f k r)
  EQ -> case f (Just x) of
    Just y -> prim'seq y (Bin n k2 y l r)
    Nothing -> glue l r

alterF :: (Functor f, Ord k) => (Maybe a -> f (Maybe a)) -> k -> Map k a -> f (Map k a)
alterF f k m = fmap (\new -> alter (\_ -> new) k m) (f (lookup k m))

unionWith :: Ord k => (a -> a -> a) -> Map k a -> Map k a -> Map k a
unionWith f = unionWithKey (\_ x y -> f x y)

unionWithKey :: Ord k => (k -> a -> a -> a) -> Map k a -> Map k a -> Map k a
unionWithKey _ t1 Tip = t1
unionWithKey f t1 (Bin _ k x Tip Tip) = insertWithKeyR f k x t1
unionWithKey f (Bin _ k x Tip Tip) t2 = insertWithKey f k x t2
unionWithKey _ Tip t2 = t2
unionWithKey f (Bin _ k x l1 r1) t2 = case splitLookup k t2 of
  (l2, Nothing, r2) ->
    prim'seq x (link k x (unionWithKey f l1 l2) (unionWithKey f r1 r2))
  (l2, Just x2, r2) ->
    let y = f k x x2
    in prim'seq y (link k y (unionWithKey f l1 l2) (unionWithKey f r1 r2))

unionsWith :: (Foldable f, Ord k) => (a -> a -> a) -> f (Map k a) -> Map k a
unionsWith f ts = P.foldl' (unionWith f) Tip ts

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
           Just z -> prim'seq z (link k z l r)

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
         Just y -> let z = f k x y in prim'seq z (link k z l r)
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
               Just z -> prim'seq z (link k z l r)

map :: (a -> b) -> Map k a -> Map k b
map _ Tip = Tip
map f (Bin n k x l r) = let v = f x in prim'seq v (Bin n k v (map f l) (map f r))

mapWithKey :: (k -> a -> b) -> Map k a -> Map k b
mapWithKey _ Tip = Tip
mapWithKey f (Bin n k x l r) =
  let v = f k x in prim'seq v (Bin n k v (mapWithKey f l) (mapWithKey f r))

traverseWithKey :: Applicative t => (k -> a -> t b) -> Map k a -> t (Map k b)
traverseWithKey _ Tip = pure Tip
traverseWithKey f (Bin 1 k x _ _) = fmap (\y -> prim'seq y (Bin 1 k y Tip Tip)) (f k x)
traverseWithKey f (Bin n k x l r) =
  (\l' y r' -> prim'seq y (Bin n k y l' r'))
    <$> traverseWithKey f l <*> f k x <*> traverseWithKey f r

mapKeysWith :: Ord k2 => (a -> a -> a) -> (k1 -> k2) -> Map k1 a -> Map k2 a
mapKeysWith c f m = fromListWith c (foldrWithKey (\k x xs -> (f k, x) : xs) [] m)

mapMaybe :: (a -> Maybe b) -> Map k a -> Map k b
mapMaybe f = mapMaybeWithKey (\_ x -> f x)

mapMaybeWithKey :: (k -> a -> Maybe b) -> Map k a -> Map k b
mapMaybeWithKey _ Tip = Tip
mapMaybeWithKey f (Bin _ k x l r) = case f k x of
  Just y -> prim'seq y (link k y (mapMaybeWithKey f l) (mapMaybeWithKey f r))
  Nothing -> link2 (mapMaybeWithKey f l) (mapMaybeWithKey f r)

mapEither :: (a -> Either b c) -> Map k a -> (Map k b, Map k c)
mapEither f = mapEitherWithKey (\_ x -> f x)

mapEitherWithKey :: (k -> a -> Either b c) -> Map k a -> (Map k b, Map k c)
mapEitherWithKey _ Tip = (Tip, Tip)
mapEitherWithKey f (Bin _ k x l r) = case mapEitherWithKey f l of
  (l1, l2) -> case mapEitherWithKey f r of
    (r1, r2) -> case f k x of
      Left y -> prim'seq y (pair (link k y l1 r1) (link2 l2 r2))
      Right z -> prim'seq z (pair (link2 l1 r1) (link k z l2 r2))

fromSet :: (k -> a) -> S.Set k -> Map k a
fromSet _ S.Tip = Tip
fromSet f (S.Bin n k l r) = let v = f k in prim'seq v (Bin n k v (fromSet f l) (fromSet f r))

fromList :: Ord k => [(k, a)] -> Map k a
fromList xs = P.foldl' (\m (k, x) -> insert k x m) Tip xs

fromListWith :: Ord k => (a -> a -> a) -> [(k, a)] -> Map k a
fromListWith f xs = P.foldl' (\m (k, x) -> insertWith f k x m) Tip xs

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
      | k1 == k2 = let y = f k2 x2 x1 in prim'seq y (combineEq ((k2, y) : rest))
      | otherwise = (k1, x1) : combineEq ((k2, x2) : rest)
    combineEq ys = ys

-- Every other value is stored unevaluated, as in containers 0.7.
fromDistinctAscList :: [(k, a)] -> Map k a
fromDistinctAscList = go Nada
  where
    go stk [] = linkStack Tip stk
    go stk ((k, x) : rest) = pushed (pushTop (singleton k x) stk) rest
    pushed (t, stk) [] = linkStack t stk
    pushed (t, stk) ((k, x) : rest) = go (Push k x t stk) rest
