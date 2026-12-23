-- Finite maps as weight-balanced trees (ADR 0049), as in the containers package
-- (Adams' trees with the parameters delta = 3 and ratio = 2). Data.Map.Strict and
-- Data.IntMap.Strict export the functions that the ADR lists. Values are forced
-- before they are stored.
module Data.Map.Internal
  ( Map (..)
  , null
  , size
  , empty
  , singleton
  , member
  , notMember
  , insert
  , insertWith
  , lookup
  , findWithDefault
  , (!)
  , adjust
  , delete
  , union
  , map
  , mapMaybe
  , mapWithKey
  , filter
  , elems
  , keys
  , keysSet
  , toList
  , toAscList
  , fromList
  , fromListWith
  , fromSet
  , Identity (..)
  , foldlWithKey
  , balance
  , bin
  , glue
  , insertMax
  , link
  , link2
  ) where

import Data.Functor.Identity (Identity (..))
import Prelude hiding (filter, lookup, map, null, toList)
import qualified Prelude as P
import qualified Data.Set.Internal as S

infixl 9 !

data Map k a = Tip | Bin Int k a (Map k a) (Map k a)

size :: Map k a -> Int
size Tip = 0
size (Bin n _ _ _ _) = n

null :: Map k a -> Bool
null Tip = True
null _ = False

empty :: Map k a
empty = Tip

singleton :: k -> a -> Map k a
singleton k x = prim'seq x (Bin 1 k x Tip Tip)

insert :: Ord k => k -> a -> Map k a -> Map k a
insert k x m = insertWith const k x m

-- `insertWith f k new m`: `f new old` when `k` is in `m`.
insertWith :: Ord k => (a -> a -> a) -> k -> a -> Map k a -> Map k a
insertWith _ k x Tip = singleton k x
insertWith f k x (Bin n k2 y l r) = case compare k k2 of
  LT -> balance k2 y (insertWith f k x l) r
  GT -> balance k2 y l (insertWith f k x r)
  EQ -> let v = f x y in prim'seq v (Bin n k v l r)

lookup :: Ord k => k -> Map k a -> Maybe a
lookup _ Tip = Nothing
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

adjust :: Ord k => (a -> a) -> k -> Map k a -> Map k a
adjust _ _ Tip = Tip
adjust f k (Bin n k2 x l r) = case compare k k2 of
  LT -> Bin n k2 x (adjust f k l) r
  GT -> Bin n k2 x l (adjust f k r)
  EQ -> let v = f x in prim'seq v (Bin n k2 v l r)

delete :: Ord k => k -> Map k a -> Map k a
delete _ Tip = Tip
delete k (Bin _ k2 x l r) = case compare k k2 of
  LT -> balance k2 x (delete k l) r
  GT -> balance k2 x l (delete k r)
  EQ -> glue l r

-- Left-biased: the value of the left map is kept for a key in both.
union :: Ord k => Map k a -> Map k a -> Map k a
union l r = foldlWithKey (\m k x -> insertWith (\_ old -> old) k x m) l r

foldlWithKey :: (b -> k -> a -> b) -> b -> Map k a -> b
foldlWithKey _ z Tip = z
foldlWithKey f z (Bin _ k x l r) =
  let zl = foldlWithKey f z l
      zx = f zl k x
  in prim'seq zl (prim'seq zx (foldlWithKey f zx r))

toAscList :: Map k a -> [(k, a)]
toAscList m = go m []
  where
    go Tip acc = acc
    go (Bin _ k x l r) acc = go l ((k, x) : go r acc)

toList :: Map k a -> [(k, a)]
toList = toAscList

elems :: Map k a -> [a]
elems m = P.map snd (toAscList m)

keys :: Map k a -> [k]
keys m = P.map fst (toAscList m)

fromList :: Ord k => [(k, a)] -> Map k a
fromList = P.foldl (\m (k, v) -> insert k v m) empty

fromListWith :: Ord k => (a -> a -> a) -> [(k, a)] -> Map k a
fromListWith f xs = go empty xs
  where
    go m [] = m
    go m ((k, v):rest) =
      let m' = insertWith f k v m
      in prim'seq m' (go m' rest)

fromSet :: (k -> a) -> S.Set k -> Map k a
fromSet _ S.Tip = Tip
fromSet f (S.Bin n k l r) =
  let v = f k
      l' = fromSet f l
      r' = fromSet f r
  in prim'seq v (prim'seq l' (prim'seq r' (Bin n k v l' r')))

keysSet :: Map k a -> S.Set k
keysSet Tip = S.Tip
keysSet (Bin n k _ l r) = S.Bin n k (keysSet l) (keysSet r)

filter :: (a -> Bool) -> Map k a -> Map k a
filter _ Tip = Tip
filter p (Bin _ k x l r) =
  let l' = filter p l
      r' = filter p r
  in if p x then link k x l' r' else link2 l' r'

mapMaybe :: (a -> Maybe b) -> Map k a -> Map k b
mapMaybe _ Tip = Tip
mapMaybe f (Bin _ k x l r) =
  let l' = mapMaybe f l
      r' = mapMaybe f r
  in case f x of
       Just y -> prim'seq y (link k y l' r')
       Nothing -> link2 l' r'

map :: (a -> b) -> Map k a -> Map k b
map _ Tip = Tip
map f (Bin n k x l r) =
  let v = f x
  in prim'seq v (Bin n k v (map f l) (map f r))

mapWithKey :: (k -> a -> b) -> Map k a -> Map k b
mapWithKey _ Tip = Tip
mapWithKey f (Bin n k x l r) =
  let v = f k x
  in prim'seq v (Bin n k v (mapWithKey f l) (mapWithKey f r))

instance (Eq k, Eq a) => Eq (Map k a) where
  a == b = size a == size b && toAscList a == toAscList b

instance (Show k, Show a) => Show (Map k a) where
  showsPrec d m = showParen (d > 10) (showString "fromList " . shows (toAscList m))

instance Functor (Map k) where
  fmap = map

instance Foldable (Map k) where
  foldr _ z Tip = z
  foldr f z (Bin _ _ x l r) = foldr f (f x (foldr f z r)) l
  foldl _ z Tip = z
  foldl f z (Bin _ _ x l r) = foldl f (f (foldl f z l) x) r
  null Tip = True
  null _ = False
  length = size

instance Traversable (Map k) where
  traverse _ Tip = pure Tip
  traverse f (Bin n k x l r) =
    (\l' x' r' -> prim'seq x' (Bin n k x' l' r')) <$> traverse f l <*> f x <*> traverse f r

-- Balancing -----------------------------------------------------------------------

glue :: Map k a -> Map k a -> Map k a
glue Tip r = r
glue l Tip = l
glue l r =
  if size l > size r
    then case maxView l of (k, x, l') -> balance k x l' r
    else case minView r of (k, x, r') -> balance k x l r'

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

minView :: Map k a -> (k, a, Map k a)
minView (Bin _ k x Tip r) = (k, x, r)
minView (Bin _ k x l r) = case minView l of (km, xm, l') -> (km, xm, balance k x l' r)
minView Tip = error "Data.Map.minView: empty map"

maxView :: Map k a -> (k, a, Map k a)
maxView (Bin _ k x l Tip) = (k, x, l)
maxView (Bin _ k x l r) = case maxView r of (km, xm, r') -> (km, xm, balance k x l r')
maxView Tip = error "Data.Map.maxView: empty map"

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
