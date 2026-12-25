-- Made by scripts/gen-vector.py from Data/Vector/vector.hs.in. Do not edit.
{-# LANGUAGE BangPatterns, FlexibleContexts, MagicHash, RankNTypes, TypeFamilies, UnboxedTuples #-}
-- `Data.Vector.Unboxed` with the names and the results of vector 0.13.2.0 (ADR 0206). The
-- elements are kept without a box each.
module Data.Vector.Unboxed
  (
  Vector, MVector, length, null, (!), (!?), head, last, unsafeIndex, unsafeHead,
  unsafeLast, indexM, headM, lastM, unsafeIndexM, unsafeHeadM, unsafeLastM, slice, init,
  tail, take, drop, splitAt, uncons, unsnoc, unsafeSlice, unsafeInit, unsafeTail,
  unsafeTake, unsafeDrop, empty, singleton, replicate, generate, iterateN, replicateM,
  generateM, iterateNM, unfoldr, unfoldrN, unfoldrExactN, unfoldrM, unfoldrNM,
  unfoldrExactNM, constructN, constructrN, enumFromN, enumFromStepN, enumFromTo,
  enumFromThenTo, cons, snoc, (++), concat, force, (//), update, update_, unsafeUpd,
  unsafeUpdate, unsafeUpdate_, accum, accumulate, accumulate_, unsafeAccum,
  unsafeAccumulate, unsafeAccumulate_, reverse, backpermute, unsafeBackpermute, indexed,
  map, imap, concatMap, mapM, imapM, mapM_, imapM_, forM, forM_, iforM, iforM_, zipWith,
  zipWith3, zipWith4, zipWith5, zipWith6, izipWith, izipWith3, izipWith4, izipWith5,
  izipWith6, zip, zip3, zip4, zip5, zip6, zipWithM, izipWithM, zipWithM_, izipWithM_,
  unzip, unzip3, unzip4, unzip5, unzip6, filter, ifilter, filterM, uniq, mapMaybe,
  imapMaybe, mapMaybeM, imapMaybeM, takeWhile, dropWhile, partition,
  unstablePartition, partitionWith, span, break, spanR, breakR, groupBy, group, elem,
  notElem, find, findIndex, findIndexR, findIndices, elemIndex, elemIndices, foldl, foldl1,
  foldl', foldl1', foldr, foldr1, foldr', foldr1', ifoldl, ifoldl', ifoldr, ifoldr',
  foldMap, foldMap', all, any, and, or, sum, product, maximum, maximumBy, maximumOn,
  minimum, minimumBy, minimumOn, minIndex, minIndexBy, maxIndex, maxIndexBy, foldM, ifoldM,
  foldM', ifoldM', fold1M, fold1M', foldM_, ifoldM_, foldM'_, ifoldM'_, fold1M_, fold1M'_,
  prescanl, prescanl', postscanl, postscanl', scanl, scanl', scanl1,
  scanl1', iscanl, iscanl', prescanr, prescanr', postscanr, postscanr', scanr, scanr',
  scanr1, scanr1', iscanr, iscanr', eqBy, cmpBy, toList, fromList, fromListN,
  create, createT, modify, freeze, thaw, copy, unsafeFreeze, unsafeThaw, unsafeCopy,
  Unbox
  ) where

import Control.Monad.Primitive (PrimMonad (..), RealWorld, primitive_)
import Control.Monad.ST (ST, runST)
import Data.Vector.Internal.Unboxed
import GHC.Exts (State#, realWorld#)
import qualified GHC.IsList as L
import Prelude hiding
  ( all, and, any, break, concat, concatMap, drop, dropWhile, elem, enumFromThenTo, enumFromTo
  , filter, foldMap, foldl, foldl', foldl1, foldr, foldr1, head, init, last, length, map, mapM, mapM_
  , maximum, minimum, notElem, null, or, product, replicate, reverse, scanl, scanl1, scanr, scanr1
  , sequence, sequence_, span, splitAt, sum, tail, take, takeWhile, unzip, unzip3, zip, zip3
  , zipWith, zipWith3, (++)
  )
import qualified Prelude as P

infixl 9 !, !?
infixr 5 ++
infix 4 `elem`, `notElem`

-- Loops that write a new vector, without a list in between ------------------------------------

-- The vector of length `n` that `fill` writes.
build :: Unbox a => Int -> (MVector RealWorld a -> State# RealWorld -> State# RealWorld) -> Vector a
build n fill = case newM (max n 0) realWorld# of
  (# s, m #) -> case fill m s of
    s1 -> case freezeM m s1 of
      (# _, v #) -> v
{-# INLINE build #-}

-- The first elements of a vector of length `n`; `fill` returns how many it wrote.
buildMax :: Unbox a => Int -> (MVector RealWorld a -> State# RealWorld -> (# State# RealWorld, Int #)) -> Vector a
buildMax n fill = case newM (max n 0) realWorld# of
  (# s, m #) -> case fill m s of
    (# s1, k #) -> case freezeM m s1 of
      (# _, v #) -> unsafeSlice 0 k v
{-# INLINE buildMax #-}

-- The element `i` is `f i`, whose tuple is evaluated when the vector is made.
tabulate :: Unbox a => Int -> (Int -> (# a #)) -> Vector a
tabulate n f = build n (fill 0)
  where
    fill i m s
      | i >= n = s
      | otherwise = case f i of (# x #) -> case writeM m i x s of s1 -> fill (i + 1) m s1
{-# INLINE tabulate #-}

-- The errors of vector ----------------------------------------------------------------

indexError :: Int -> Int -> a
indexError i n = error ("index out of bounds " P.++ show (i, n))
{-# NOINLINE indexError #-}

sliceError :: Int -> Int -> Int -> a
sliceError i n len = error ("invalid slice " P.++ show (i, n, len))
{-# NOINLINE sliceError #-}

emptyError :: a
emptyError = error "empty stream"

checkIndex :: Int -> Int -> a -> a
checkIndex i n x = if i >= 0 && i < n then x else indexError i n
{-# INLINE checkIndex #-}

-- Accessors ---------------------------------------------------------------------------

null :: Unbox a => Vector a -> Bool
null v = length v == 0

(!) :: Unbox a => Vector a -> Int -> a
v ! i = checkIndex i (length v) (unsafeIndex v i)
{-# INLINE (!) #-}

(!?) :: Unbox a => Vector a -> Int -> Maybe a
v !? i
  | i >= 0 && i < length v = case at v i of (# x #) -> Just x
  | otherwise = Nothing

head :: Unbox a => Vector a -> a
head v = v ! 0

last :: Unbox a => Vector a -> a
last v = v ! (length v - 1)

unsafeIndex :: Unbox a => Vector a -> Int -> a
unsafeIndex v i = case at v i of (# x #) -> x
{-# INLINE unsafeIndex #-}

unsafeHead :: Unbox a => Vector a -> a
unsafeHead v = unsafeIndex v 0

unsafeLast :: Unbox a => Vector a -> a
unsafeLast v = unsafeIndex v (length v - 1)

indexM :: (Unbox a, Monad m) => Vector a -> Int -> m a
indexM v i = checkIndex i (length v) (unsafeIndexM v i)

headM :: (Unbox a, Monad m) => Vector a -> m a
headM v = indexM v 0

lastM :: (Unbox a, Monad m) => Vector a -> m a
lastM v = indexM v (length v - 1)

unsafeIndexM :: (Unbox a, Monad m) => Vector a -> Int -> m a
unsafeIndexM v i = case at v i of (# x #) -> return x

unsafeHeadM :: (Unbox a, Monad m) => Vector a -> m a
unsafeHeadM v = unsafeIndexM v 0

unsafeLastM :: (Unbox a, Monad m) => Vector a -> m a
unsafeLastM v = unsafeIndexM v (length v - 1)

-- Slices share the elements -------------------------------------------------------------

-- `i + n` could overflow, so the check subtracts.
slice :: Unbox a => Int -> Int -> Vector a -> Vector a
slice i n v
  | i >= 0 && n >= 0 && n <= len - i = unsafeSlice i n v
  | otherwise = sliceError i n len
  where
    len = length v

init :: Unbox a => Vector a -> Vector a
init v = slice 0 (length v - 1) v

tail :: Unbox a => Vector a -> Vector a
tail v = slice 1 (length v - 1) v

take :: Unbox a => Int -> Vector a -> Vector a
take n v = unsafeSlice 0 (min (max n 0) (length v)) v

drop :: Unbox a => Int -> Vector a -> Vector a
drop n v = unsafeSlice k (length v - k) v
  where
    k = min (max n 0) (length v)

splitAt :: Unbox a => Int -> Vector a -> (Vector a, Vector a)
splitAt n v = (take n v, drop n v)

uncons :: Unbox a => Vector a -> Maybe (a, Vector a)
uncons v = fmap (\x -> (x, unsafeTail v)) (v !? 0)

unsnoc :: Unbox a => Vector a -> Maybe (Vector a, a)
unsnoc v = fmap (\x -> (unsafeInit v, x)) (v !? (length v - 1))

unsafeInit :: Unbox a => Vector a -> Vector a
unsafeInit v = unsafeSlice 0 (length v - 1) v

unsafeTail :: Unbox a => Vector a -> Vector a
unsafeTail v = unsafeSlice 1 (length v - 1) v

unsafeTake :: Unbox a => Int -> Vector a -> Vector a
unsafeTake n v = unsafeSlice 0 n v

unsafeDrop :: Unbox a => Int -> Vector a -> Vector a
unsafeDrop n v = unsafeSlice n (length v - n) v

-- Construction --------------------------------------------------------------------------

empty :: Unbox a => Vector a
empty = build 0 (\_ s -> s)

singleton :: Unbox a => a -> Vector a
singleton x = tabulate 1 (\_ -> (# x #))

replicate :: Unbox a => Int -> a -> Vector a
replicate n x = tabulate n (\_ -> (# x #))

generate :: Unbox a => Int -> (Int -> a) -> Vector a
generate n f = tabulate n (\i -> (# f i #))

iterateN :: Unbox a => Int -> (a -> a) -> a -> Vector a
iterateN n f x0 = build n (fill 0 x0)
  where
    fill i x m s
      | i >= n = s
      | otherwise = case writeM m i x s of s1 -> fill (i + 1) (f x) m s1

replicateM :: (Unbox a, Monad m) => Int -> m a -> m (Vector a)
replicateM n m = generateM n (\_ -> m)

generateM :: (Unbox a, Monad m) => Int -> (Int -> m a) -> m (Vector a)
generateM n f = go 0 >>= \xs -> return (fromListN n xs)
  where
    go i
      | i >= n = return []
      | otherwise = f i >>= \x -> go (i + 1) >>= \xs -> return (x : xs)

iterateNM :: (Unbox a, Monad m) => Int -> (a -> m a) -> a -> m (Vector a)
iterateNM n f x0
  | n <= 0 = return empty
  | otherwise = go 1 x0 >>= \xs -> return (fromListN n (x0 : xs))
  where
    go i x
      | i >= n = return []
      | otherwise = f x >>= \y -> go (i + 1) y >>= \ys -> return (y : ys)

unfoldr :: Unbox a => (b -> Maybe (a, b)) -> b -> Vector a
unfoldr f z = fromList (go z)
  where
    go b = case f b of
      Just (x, b') -> x : go b'
      Nothing -> []

unfoldrN :: Unbox a => Int -> (b -> Maybe (a, b)) -> b -> Vector a
unfoldrN n f z = buildMax n (fill 0 z)
  where
    fill i b m s
      | i >= n = (# s, max n 0 #)
      | otherwise = case f b of
          Just (x, b') -> case writeM m i x s of s1 -> fill (i + 1) b' m s1
          Nothing -> (# s, i #)

unfoldrExactN :: Unbox a => Int -> (b -> (a, b)) -> b -> Vector a
unfoldrExactN n f z = build n (fill 0 z)
  where
    fill i b m s
      | i >= n = s
      | otherwise = case f b of
          (x, b') -> case writeM m i x s of s1 -> fill (i + 1) b' m s1

unfoldrM :: (Unbox a, Monad m) => (b -> m (Maybe (a, b))) -> b -> m (Vector a)
unfoldrM f z = go z >>= \xs -> return (fromList xs)
  where
    go b = f b >>= \r -> case r of
      Just (x, b') -> go b' >>= \xs -> return (x : xs)
      Nothing -> return []

unfoldrNM :: (Unbox a, Monad m) => Int -> (b -> m (Maybe (a, b))) -> b -> m (Vector a)
unfoldrNM n f z = go n z >>= \xs -> return (fromListN n xs)
  where
    go k b
      | k <= 0 = return []
      | otherwise = f b >>= \r -> case r of
          Just (x, b') -> go (k - 1) b' >>= \xs -> return (x : xs)
          Nothing -> return []

unfoldrExactNM :: (Unbox a, Monad m) => Int -> (b -> m (a, b)) -> b -> m (Vector a)
unfoldrExactNM n f z = go n z >>= \xs -> return (fromListN n xs)
  where
    go k b
      | k <= 0 = return []
      | otherwise = f b >>= \(x, b') -> go (k - 1) b' >>= \xs -> return (x : xs)

-- The function sees the elements that are already written, as a slice of the new vector.
constructN :: Unbox a => Int -> (Vector a -> a) -> Vector a
constructN n f = checkLength n (build n (fill 0))
  where
    fill i m s
      | i >= n = s
      | otherwise = case freezeM m s of
          (# s1, v #) -> let x = f (unsafeSlice 0 i v) in case writeM m i x s1 of s2 -> fill (i + 1) m s2

constructrN :: Unbox a => Int -> (Vector a -> a) -> Vector a
constructrN n f = checkLength n (build n (fill 0))
  where
    fill i m s
      | i >= n = s
      | otherwise = case freezeM m s of
          (# s1, v #) ->
            let x = f (unsafeSlice (n - i) i v)
             in case writeM m (n - i - 1) x s1 of s2 -> fill (i + 1) m s2

checkLength :: Int -> a -> a
checkLength n x = if n >= 0 then x else error ("negative length " P.++ show n)

enumFromN :: (Unbox a, Num a) => a -> Int -> Vector a
enumFromN x n = enumFromStepN x 1 n

enumFromStepN :: (Unbox a, Num a) => a -> a -> Int -> Vector a
enumFromStepN x y n = x `seq` y `seq` iterateN n (+ y) x

enumFromTo :: (Unbox a, Enum a) => a -> a -> Vector a
enumFromTo x y = fromList [x .. y]

enumFromThenTo :: (Unbox a, Enum a) => a -> a -> a -> Vector a
enumFromThenTo x y z = fromList [x, y .. z]

cons :: Unbox a => a -> Vector a -> Vector a
cons x v = build (length v + 1) (\m s -> case writeM m 0 x s of s1 -> copyM m 1 v s1)

snoc :: Unbox a => Vector a -> a -> Vector a
snoc v x = build (n + 1) (\m s -> case copyM m 0 v s of s1 -> writeM m n x s1)
  where
    n = length v

(++) :: Unbox a => Vector a -> Vector a -> Vector a
v ++ w = build (length v + length w) (\m s -> case copyM m 0 v s of s1 -> copyM m (length v) w s1)

concat :: Unbox a => [Vector a] -> Vector a
concat vs = build (P.foldl' (\n v -> n + length v) 0 vs) (fill 0 vs)
  where
    fill _ [] _ s = s
    fill i (w : ws) m s = case copyM m i w s of s1 -> fill (i + length w) ws m s1

force :: Unbox a => Vector a -> Vector a
force v = build (length v) (\m s -> copyM m 0 v s)

-- Updates --------------------------------------------------------------------------------

-- A copy of the vector after `put` has changed it for each element of the list.
modifyWith :: Unbox a => (Int -> MVector RealWorld a -> b -> State# RealWorld -> State# RealWorld) -> Vector a -> [b] -> Vector a
modifyWith put v us = build n (\m s -> case copyM m 0 v s of s1 -> go us m s1)
  where
    n = length v
    go [] _ s = s
    go (y : ys) m s = case put n m y s of s1 -> go ys m s1

(//) :: Unbox a => Vector a -> [(Int, a)] -> Vector a
(//) = modifyWith (\n m (i, x) s -> if i >= 0 && i < n then writeM m i x s else case indexError i n of () -> s)

update :: Unbox a => Vector a -> Vector (Int, a) -> Vector a
update v w = v // toList w

update_ :: Unbox a => Vector a -> Vector Int -> Vector a -> Vector a
update_ v is w = v // P.zip (toList is) (toList w)

unsafeUpd :: Unbox a => Vector a -> [(Int, a)] -> Vector a
unsafeUpd = modifyWith (\_ m (i, x) s -> writeM m i x s)

unsafeUpdate :: Unbox a => Vector a -> Vector (Int, a) -> Vector a
unsafeUpdate v w = unsafeUpd v (toList w)

unsafeUpdate_ :: Unbox a => Vector a -> Vector Int -> Vector a -> Vector a
unsafeUpdate_ v is w = unsafeUpd v (P.zip (toList is) (toList w))

accum :: Unbox a => (a -> b -> a) -> Vector a -> [(Int, b)] -> Vector a
accum f = modifyWith (\n m (i, y) s -> if i >= 0 && i < n then accumM f m i y s else case indexError i n of () -> s)

accumulate :: (Unbox a, Unbox b) => (a -> b -> a) -> Vector a -> Vector (Int, b) -> Vector a
accumulate f v w = accum f v (toList w)

accumulate_ :: (Unbox a, Unbox b) => (a -> b -> a) -> Vector a -> Vector Int -> Vector b -> Vector a
accumulate_ f v is w = accum f v (P.zip (toList is) (toList w))

unsafeAccum :: Unbox a => (a -> b -> a) -> Vector a -> [(Int, b)] -> Vector a
unsafeAccum f = modifyWith (\_ m (i, y) s -> accumM f m i y s)

unsafeAccumulate :: (Unbox a, Unbox b) => (a -> b -> a) -> Vector a -> Vector (Int, b) -> Vector a
unsafeAccumulate f v w = unsafeAccum f v (toList w)

unsafeAccumulate_ :: (Unbox a, Unbox b) => (a -> b -> a) -> Vector a -> Vector Int -> Vector b -> Vector a
unsafeAccumulate_ f v is w = unsafeAccum f v (P.zip (toList is) (toList w))

accumM :: Unbox a => (a -> b -> a) -> MVector s a -> Int -> b -> State# s -> State# s
accumM f m i y s = case freezeM m s of
  (# s1, v #) -> case at v i of (# x #) -> writeM m i (f x y) s1

reverse :: Unbox a => Vector a -> Vector a
reverse v = tabulate n (\i -> at v (n - 1 - i))
  where
    n = length v

backpermute :: Unbox a => Vector a -> Vector Int -> Vector a
backpermute v is = v `seq` tabulate (length is) (\j -> case at is j of
  (# i #) -> if i >= 0 && i < length v then at v i else case indexError i (length v) of () -> at v i)

unsafeBackpermute :: Unbox a => Vector a -> Vector Int -> Vector a
unsafeBackpermute v is = v `seq` tabulate (length is) (\j -> case at is j of (# i #) -> at v i)

-- Maps -------------------------------------------------------------------------------------

indexed :: Unbox a => Vector a -> Vector (Int, a)
indexed = imap (,)

map :: (Unbox a, Unbox b) => (a -> b) -> Vector a -> Vector b
map f v = tabulate (length v) (\i -> case at v i of (# x #) -> (# f x #))

imap :: (Unbox a, Unbox b) => (Int -> a -> b) -> Vector a -> Vector b
imap f v = tabulate (length v) (\i -> case at v i of (# x #) -> (# f i x #))

concatMap :: (Unbox b, Unbox a) => (a -> Vector b) -> Vector a -> Vector b
concatMap f v = concat (P.map f (toList v))

mapM :: (Unbox a, Unbox b, Monad m) => (a -> m b) -> Vector a -> m (Vector b)
mapM f = imapM (\_ x -> f x)

imapM :: (Unbox a, Unbox b, Monad m) => (Int -> a -> m b) -> Vector a -> m (Vector b)
imapM f v = generateM (length v) (\i -> case at v i of (# x #) -> f i x)

mapM_ :: (Unbox a, Monad m) => (a -> m b) -> Vector a -> m ()
mapM_ f = imapM_ (\_ x -> f x)

imapM_ :: (Unbox a, Monad m) => (Int -> a -> m b) -> Vector a -> m ()
imapM_ f v = go 0
  where
    go i
      | i >= length v = return ()
      | otherwise = case at v i of (# x #) -> f i x >> go (i + 1)

forM :: (Unbox a, Unbox b, Monad m) => Vector a -> (a -> m b) -> m (Vector b)
forM v f = mapM f v

forM_ :: (Unbox a, Monad m) => Vector a -> (a -> m b) -> m ()
forM_ v f = mapM_ f v

iforM :: (Unbox a, Unbox b, Monad m) => Vector a -> (Int -> a -> m b) -> m (Vector b)
iforM v f = imapM f v

iforM_ :: (Unbox a, Monad m) => Vector a -> (Int -> a -> m b) -> m ()
iforM_ v f = imapM_ f v

-- Zips -----------------------------------------------------------------------------------------

zipWith :: (Unbox a, Unbox b, Unbox c) => (a -> b -> c) -> Vector a -> Vector b -> Vector c
zipWith f = izipWith (\_ -> f)

izipWith :: (Unbox a, Unbox b, Unbox c) => (Int -> a -> b -> c) -> Vector a -> Vector b -> Vector c
izipWith f v1 v2 =
  tabulate (min (length v1) (length v2)) (\i -> case at v1 i of
    (# x1 #) -> case at v2 i of
      (# x2 #) -> (# f i x1 x2 #))

zipWith3 :: (Unbox a, Unbox b, Unbox c, Unbox d) => (a -> b -> c -> d) -> Vector a -> Vector b -> Vector c -> Vector d
zipWith3 f = izipWith3 (\_ -> f)

izipWith3 :: (Unbox a, Unbox b, Unbox c, Unbox d) => (Int -> a -> b -> c -> d) -> Vector a -> Vector b -> Vector c -> Vector d
izipWith3 f v1 v2 v3 =
  tabulate (min (length v1) (min (length v2) (length v3))) (\i -> case at v1 i of
    (# x1 #) -> case at v2 i of
      (# x2 #) -> case at v3 i of
        (# x3 #) -> (# f i x1 x2 x3 #))

zipWith4 :: (Unbox a, Unbox b, Unbox c, Unbox d, Unbox e) => (a -> b -> c -> d -> e) -> Vector a -> Vector b -> Vector c -> Vector d -> Vector e
zipWith4 f = izipWith4 (\_ -> f)

izipWith4 :: (Unbox a, Unbox b, Unbox c, Unbox d, Unbox e) => (Int -> a -> b -> c -> d -> e) -> Vector a -> Vector b -> Vector c -> Vector d -> Vector e
izipWith4 f v1 v2 v3 v4 =
  tabulate (min (length v1) (min (length v2) (min (length v3) (length v4)))) (\i -> case at v1 i of
    (# x1 #) -> case at v2 i of
      (# x2 #) -> case at v3 i of
        (# x3 #) -> case at v4 i of
          (# x4 #) -> (# f i x1 x2 x3 x4 #))

zipWith5 :: (Unbox a, Unbox b, Unbox c, Unbox d, Unbox e, Unbox f) => (a -> b -> c -> d -> e -> f) -> Vector a -> Vector b -> Vector c -> Vector d -> Vector e -> Vector f
zipWith5 f = izipWith5 (\_ -> f)

izipWith5 :: (Unbox a, Unbox b, Unbox c, Unbox d, Unbox e, Unbox f) => (Int -> a -> b -> c -> d -> e -> f) -> Vector a -> Vector b -> Vector c -> Vector d -> Vector e -> Vector f
izipWith5 f v1 v2 v3 v4 v5 =
  tabulate (min (length v1) (min (length v2) (min (length v3) (min (length v4) (length v5))))) (\i -> case at v1 i of
    (# x1 #) -> case at v2 i of
      (# x2 #) -> case at v3 i of
        (# x3 #) -> case at v4 i of
          (# x4 #) -> case at v5 i of
            (# x5 #) -> (# f i x1 x2 x3 x4 x5 #))

zipWith6 :: (Unbox a, Unbox b, Unbox c, Unbox d, Unbox e, Unbox f, Unbox g) => (a -> b -> c -> d -> e -> f -> g) -> Vector a -> Vector b -> Vector c -> Vector d -> Vector e -> Vector f -> Vector g
zipWith6 f = izipWith6 (\_ -> f)

izipWith6 :: (Unbox a, Unbox b, Unbox c, Unbox d, Unbox e, Unbox f, Unbox g) => (Int -> a -> b -> c -> d -> e -> f -> g) -> Vector a -> Vector b -> Vector c -> Vector d -> Vector e -> Vector f -> Vector g
izipWith6 f v1 v2 v3 v4 v5 v6 =
  tabulate (min (length v1) (min (length v2) (min (length v3) (min (length v4) (min (length v5) (length v6)))))) (\i -> case at v1 i of
    (# x1 #) -> case at v2 i of
      (# x2 #) -> case at v3 i of
        (# x3 #) -> case at v4 i of
          (# x4 #) -> case at v5 i of
            (# x5 #) -> case at v6 i of
              (# x6 #) -> (# f i x1 x2 x3 x4 x5 x6 #))

zip :: (Unbox a, Unbox b) => Vector a -> Vector b -> Vector (a, b)
zip = zipWith (,)

zip3 :: (Unbox a, Unbox b, Unbox c) => Vector a -> Vector b -> Vector c -> Vector (a, b, c)
zip3 = zipWith3 (,,)

zip4 :: (Unbox a, Unbox b, Unbox c, Unbox d) => Vector a -> Vector b -> Vector c -> Vector d -> Vector (a, b, c, d)
zip4 = zipWith4 (,,,)

zip5 :: (Unbox a, Unbox b, Unbox c, Unbox d, Unbox e) => Vector a -> Vector b -> Vector c -> Vector d -> Vector e -> Vector (a, b, c, d, e)
zip5 = zipWith5 (,,,,)

zip6 :: (Unbox a, Unbox b, Unbox c, Unbox d, Unbox e, Unbox f) => Vector a -> Vector b -> Vector c -> Vector d -> Vector e -> Vector f -> Vector (a, b, c, d, e, f)
zip6 = zipWith6 (,,,,,)

unzip :: (Unbox a, Unbox b) => Vector (a, b) -> (Vector a, Vector b)
unzip v = (map fst v, map snd v)

unzip3 :: (Unbox a, Unbox b, Unbox c) => Vector (a, b, c) -> (Vector a, Vector b, Vector c)
unzip3 v =
  ( map (\(x, _, _) -> x) v
  , map (\(_, x, _) -> x) v
  , map (\(_, _, x) -> x) v
  )

unzip4 :: (Unbox a, Unbox b, Unbox c, Unbox d) => Vector (a, b, c, d) -> (Vector a, Vector b, Vector c, Vector d)
unzip4 v =
  ( map (\(x, _, _, _) -> x) v
  , map (\(_, x, _, _) -> x) v
  , map (\(_, _, x, _) -> x) v
  , map (\(_, _, _, x) -> x) v
  )

unzip5 :: (Unbox a, Unbox b, Unbox c, Unbox d, Unbox e) => Vector (a, b, c, d, e) -> (Vector a, Vector b, Vector c, Vector d, Vector e)
unzip5 v =
  ( map (\(x, _, _, _, _) -> x) v
  , map (\(_, x, _, _, _) -> x) v
  , map (\(_, _, x, _, _) -> x) v
  , map (\(_, _, _, x, _) -> x) v
  , map (\(_, _, _, _, x) -> x) v
  )

unzip6 :: (Unbox a, Unbox b, Unbox c, Unbox d, Unbox e, Unbox f) => Vector (a, b, c, d, e, f) -> (Vector a, Vector b, Vector c, Vector d, Vector e, Vector f)
unzip6 v =
  ( map (\(x, _, _, _, _, _) -> x) v
  , map (\(_, x, _, _, _, _) -> x) v
  , map (\(_, _, x, _, _, _) -> x) v
  , map (\(_, _, _, x, _, _) -> x) v
  , map (\(_, _, _, _, x, _) -> x) v
  , map (\(_, _, _, _, _, x) -> x) v
  )

zipWithM :: (Unbox a, Unbox b, Unbox c, Monad m) => (a -> b -> m c) -> Vector a -> Vector b -> m (Vector c)
zipWithM f = izipWithM (\_ x y -> f x y)

izipWithM :: (Unbox a, Unbox b, Unbox c, Monad m) => (Int -> a -> b -> m c) -> Vector a -> Vector b -> m (Vector c)
izipWithM f v w = generateM (min (length v) (length w)) (\i -> case at v i of
  (# x #) -> case at w i of (# y #) -> f i x y)

zipWithM_ :: (Unbox a, Unbox b, Monad m) => (a -> b -> m c) -> Vector a -> Vector b -> m ()
zipWithM_ f = izipWithM_ (\_ x y -> f x y)

izipWithM_ :: (Unbox a, Unbox b, Monad m) => (Int -> a -> b -> m c) -> Vector a -> Vector b -> m ()
izipWithM_ f v w = imapM_ (\i x -> case at w i of (# y #) -> f i x y) (take (length w) v)

-- Filters ------------------------------------------------------------------------------------

filter :: Unbox a => (a -> Bool) -> Vector a -> Vector a
filter p = ifilter (\_ x -> p x)

ifilter :: Unbox a => (Int -> a -> Bool) -> Vector a -> Vector a
ifilter p = imapMaybe (\i x -> if p i x then Just x else Nothing)

filterM :: (Unbox a, Monad m) => (a -> m Bool) -> Vector a -> m (Vector a)
filterM p = mapMaybeM (\x -> p x >>= \b -> return (if b then Just x else Nothing))

uniq :: (Unbox a, Eq a) => Vector a -> Vector a
uniq v
  | null v = empty
  | otherwise = case at v 0 of (# x #) -> buildMax (length v) (\m s -> case writeM m 0 x s of s1 -> fill 1 1 x m s1)
  where
    -- `y` is the last element that is written.
    fill i k y m s
      | i >= length v = (# s, k #)
      | otherwise = case at v i of
          (# x #)
            | x == y -> fill (i + 1) k y m s
            | otherwise -> case writeM m k x s of s1 -> fill (i + 1) (k + 1) x m s1

mapMaybe :: (Unbox a, Unbox b) => (a -> Maybe b) -> Vector a -> Vector b
mapMaybe f = imapMaybe (\_ x -> f x)

imapMaybe :: (Unbox a, Unbox b) => (Int -> a -> Maybe b) -> Vector a -> Vector b
imapMaybe f v = buildMax (length v) (fill 0 0)
  where
    fill i k m s
      | i >= length v = (# s, k #)
      | otherwise = case at v i of
          (# x #) -> case f i x of
            Just y -> case writeM m k y s of s1 -> fill (i + 1) (k + 1) m s1
            Nothing -> fill (i + 1) k m s

mapMaybeM :: (Unbox a, Unbox b, Monad m) => (a -> m (Maybe b)) -> Vector a -> m (Vector b)
mapMaybeM f = imapMaybeM (\_ x -> f x)

imapMaybeM :: (Unbox a, Unbox b, Monad m) => (Int -> a -> m (Maybe b)) -> Vector a -> m (Vector b)
imapMaybeM f v = go 0 >>= \ys -> return (fromListN (length v) ys)
  where
    go i
      | i >= length v = return []
      | otherwise = case at v i of
          (# x #) -> f i x >>= \r -> case r of
            Just y -> go (i + 1) >>= \ys -> return (y : ys)
            Nothing -> go (i + 1)

takeWhile :: Unbox a => (a -> Bool) -> Vector a -> Vector a
takeWhile p v = case findIndex (not . p) v of
  Just i -> force (unsafeTake i v)
  Nothing -> force v

dropWhile :: Unbox a => (a -> Bool) -> Vector a -> Vector a
dropWhile p v = case findIndex (not . p) v of
  Just i -> unsafeDrop i v
  Nothing -> empty

-- Partitions ---------------------------------------------------------------------------------

partition :: Unbox a => (a -> Bool) -> Vector a -> (Vector a, Vector a)
partition p v = case unstablePartition p v of (ts, fs) -> (ts, reverse fs)

-- As in vector, the elements that fail the test are in the reverse order.
unstablePartition :: Unbox a => (a -> Bool) -> Vector a -> (Vector a, Vector a)
unstablePartition p v = case newM n realWorld# of
  (# s, m #) -> fill 0 0 m s
  where
    n = length v
    -- `k` of the first `i` elements passed the test.
    fill i k m s
      | i >= n = case freezeM m s of (# _, w #) -> (unsafeTake k w, unsafeDrop k w)
      | otherwise = case at v i of
          (# x #)
            | p x -> case writeM m k x s of s1 -> fill (i + 1) (k + 1) m s1
            | otherwise -> case writeM m (n - 1 - (i - k)) x s of s1 -> fill (i + 1) k m s1

partitionWith :: (Unbox a, Unbox b, Unbox c) => (a -> Either b c) -> Vector a -> (Vector b, Vector c)
partitionWith f v = case newM n realWorld# of
  (# s, l #) -> case newM n s of (# s1, r #) -> fill 0 0 l r s1
  where
    n = length v
    fill i k l r s
      | i >= n = case freezeM l s of
          (# s1, a #) -> case freezeM r s1 of (# _, b #) -> (unsafeTake k a, unsafeTake (n - k) b)
      | otherwise = case at v i of
          (# x #) -> case f x of
            Left y -> case writeM l k y s of s1 -> fill (i + 1) (k + 1) l r s1
            Right z -> case writeM r (i - k) z s of s1 -> fill (i + 1) k l r s1

span :: Unbox a => (a -> Bool) -> Vector a -> (Vector a, Vector a)
span p = break (not . p)

break :: Unbox a => (a -> Bool) -> Vector a -> (Vector a, Vector a)
break p v = case findIndex p v of
  Just i -> (unsafeTake i v, unsafeDrop i v)
  Nothing -> (v, empty)

spanR :: Unbox a => (a -> Bool) -> Vector a -> (Vector a, Vector a)
spanR p = breakR (not . p)

breakR :: Unbox a => (a -> Bool) -> Vector a -> (Vector a, Vector a)
breakR p v = case findIndexR p v of
  Just i -> (unsafeDrop (i + 1) v, unsafeTake (i + 1) v)
  Nothing -> (v, empty)

groupBy :: Unbox a => (a -> a -> Bool) -> Vector a -> [Vector a]
groupBy eq v
  | null v = []
  | otherwise = case at v 0 of
      (# h #) -> case findIndex (not . eq h) (unsafeTail v) of
        Nothing -> [v]
        Just n -> unsafeTake (n + 1) v : groupBy eq (unsafeDrop (n + 1) v)

group :: (Unbox a, Eq a) => Vector a -> [Vector a]
group = groupBy (==)

-- Searches -------------------------------------------------------------------------------------

elem :: (Unbox a, Eq a) => a -> Vector a -> Bool
elem x = any (x ==)

notElem :: (Unbox a, Eq a) => a -> Vector a -> Bool
notElem x v = not (elem x v)

find :: Unbox a => (a -> Bool) -> Vector a -> Maybe a
find p v = case findIndex p v of
  Just i -> v !? i
  Nothing -> Nothing

findIndex :: Unbox a => (a -> Bool) -> Vector a -> Maybe Int
findIndex p v = go 0
  where
    go i
      | i >= length v = Nothing
      | otherwise = case at v i of
          (# x #)
            | p x -> Just i
            | otherwise -> go (i + 1)

findIndexR :: Unbox a => (a -> Bool) -> Vector a -> Maybe Int
findIndexR p v = go (length v - 1)
  where
    go i
      | i < 0 = Nothing
      | otherwise = case at v i of
          (# x #)
            | p x -> Just i
            | otherwise -> go (i - 1)

findIndices :: Unbox a => (a -> Bool) -> Vector a -> Vector Int
findIndices p = imapMaybe (\i x -> if p x then Just i else Nothing)

elemIndex :: (Unbox a, Eq a) => a -> Vector a -> Maybe Int
elemIndex x = findIndex (x ==)

elemIndices :: (Unbox a, Eq a) => a -> Vector a -> Vector Int
elemIndices x = findIndices (x ==)

-- Folds ------------------------------------------------------------------------------------------

foldl :: Unbox b => (a -> b -> a) -> a -> Vector b -> a
foldl f = ifoldl (\acc _ x -> f acc x)

foldl1 :: Unbox a => (a -> a -> a) -> Vector a -> a
foldl1 f v
  | null v = emptyError
  | otherwise = case at v 0 of (# x #) -> foldl f x (unsafeTail v)

foldl' :: Unbox b => (a -> b -> a) -> a -> Vector b -> a
foldl' f = ifoldl' (\acc _ x -> f acc x)

foldl1' :: Unbox a => (a -> a -> a) -> Vector a -> a
foldl1' f v
  | null v = emptyError
  | otherwise = case at v 0 of (# x #) -> foldl' f x (unsafeTail v)

foldr :: Unbox a => (a -> b -> b) -> b -> Vector a -> b
foldr f = ifoldr (\_ x acc -> f x acc)

foldr1 :: Unbox a => (a -> a -> a) -> Vector a -> a
foldr1 f v
  | null v = emptyError
  | otherwise = go 0
  where
    go i = case at v i of
      (# x #)
        | i == length v - 1 -> x
        | otherwise -> f x (go (i + 1))

foldr' :: Unbox a => (a -> b -> b) -> b -> Vector a -> b
foldr' f = ifoldr' (\_ x acc -> f x acc)

foldr1' :: Unbox a => (a -> a -> a) -> Vector a -> a
foldr1' f v
  | null v = emptyError
  | otherwise = case at v (length v - 1) of (# x #) -> foldr' f x (unsafeInit v)

ifoldl :: Unbox b => (a -> Int -> b -> a) -> a -> Vector b -> a
ifoldl f z v = go 0 z
  where
    go i acc
      | i >= length v = acc
      | otherwise = case at v i of (# x #) -> go (i + 1) (f acc i x)

ifoldl' :: Unbox b => (a -> Int -> b -> a) -> a -> Vector b -> a
ifoldl' f z v = go 0 z
  where
    go i !acc
      | i >= length v = acc
      | otherwise = case at v i of (# x #) -> go (i + 1) (f acc i x)

ifoldr :: Unbox a => (Int -> a -> b -> b) -> b -> Vector a -> b
ifoldr f z v = go 0
  where
    go i
      | i >= length v = z
      | otherwise = case at v i of (# x #) -> f i x (go (i + 1))

ifoldr' :: Unbox a => (Int -> a -> b -> b) -> b -> Vector a -> b
ifoldr' f z v = go (length v - 1) z
  where
    go i !acc
      | i < 0 = acc
      | otherwise = case at v i of (# x #) -> go (i - 1) (f i x acc)

foldMap :: (Unbox a, Monoid m) => (a -> m) -> Vector a -> m
foldMap f = foldr (\x acc -> f x `mappend` acc) mempty

foldMap' :: (Unbox a, Monoid m) => (a -> m) -> Vector a -> m
foldMap' f = foldl' (\acc x -> acc `mappend` f x) mempty

all :: Unbox a => (a -> Bool) -> Vector a -> Bool
all p = foldr (\x acc -> p x && acc) True

any :: Unbox a => (a -> Bool) -> Vector a -> Bool
any p = foldr (\x acc -> p x || acc) False

and :: Vector Bool -> Bool
and = all id

or :: Vector Bool -> Bool
or = any id

sum :: (Unbox a, Num a) => Vector a -> a
sum = foldl' (+) 0

product :: (Unbox a, Num a) => Vector a -> a
product = foldl' (*) 1

maximum :: (Unbox a, Ord a) => Vector a -> a
maximum = foldl1' max

-- Of equal elements, these take the first one.
maximumBy :: Unbox a => (a -> a -> Ordering) -> Vector a -> a
maximumBy cmp = foldl1' (\x y -> case cmp x y of LT -> y; _ -> x)

maximumOn :: (Unbox a, Ord b) => (a -> b) -> Vector a -> a
maximumOn f v = fst (bestOf (\x y -> compare x y == LT) (\_ x -> (x, f x)) v)

minimum :: (Unbox a, Ord a) => Vector a -> a
minimum = foldl1' min

minimumBy :: Unbox a => (a -> a -> Ordering) -> Vector a -> a
minimumBy cmp = foldl1' (\x y -> case cmp x y of GT -> y; _ -> x)

minimumOn :: (Unbox a, Ord b) => (a -> b) -> Vector a -> a
minimumOn f v = fst (bestOf (\x y -> compare x y == GT) (\_ x -> (x, f x)) v)

maxIndex :: (Unbox a, Ord a) => Vector a -> Int
maxIndex = maxIndexBy compare

maxIndexBy :: Unbox a => (a -> a -> Ordering) -> Vector a -> Int
maxIndexBy cmp v = fst (bestOf (\x y -> cmp x y == LT) (,) v)

minIndex :: (Unbox a, Ord a) => Vector a -> Int
minIndex = minIndexBy compare

minIndexBy :: Unbox a => (a -> a -> Ordering) -> Vector a -> Int
minIndexBy cmp v = fst (bestOf (\x y -> cmp x y == GT) (,) v)

-- The first of the pairs that `mk` makes whose second part `worse` never puts behind another.
bestOf :: Unbox a => (k -> k -> Bool) -> (Int -> a -> (r, k)) -> Vector a -> (r, k)
bestOf worse mk v
  | null v = emptyError
  | otherwise = case at v 0 of (# x #) -> go 1 (mk 0 x)
  where
    go i !best
      | i >= length v = best
      | otherwise = case at v i of
          (# x #) -> let new = mk i x in go (i + 1) (if worse (snd best) (snd new) then new else best)

foldM :: (Unbox b, Monad m) => (a -> b -> m a) -> a -> Vector b -> m a
foldM f = ifoldM (\acc _ x -> f acc x)

ifoldM :: (Unbox b, Monad m) => (a -> Int -> b -> m a) -> a -> Vector b -> m a
ifoldM f z v = go 0 z
  where
    go i acc
      | i >= length v = return acc
      | otherwise = case at v i of (# x #) -> f acc i x >>= go (i + 1)

foldM' :: (Unbox b, Monad m) => (a -> b -> m a) -> a -> Vector b -> m a
foldM' f = ifoldM' (\acc _ x -> f acc x)

ifoldM' :: (Unbox b, Monad m) => (a -> Int -> b -> m a) -> a -> Vector b -> m a
ifoldM' f z v = go 0 z
  where
    go i !acc
      | i >= length v = return acc
      | otherwise = case at v i of (# x #) -> f acc i x >>= go (i + 1)

fold1M :: (Unbox a, Monad m) => (a -> a -> m a) -> Vector a -> m a
fold1M f v
  | null v = emptyError
  | otherwise = case at v 0 of (# x #) -> foldM f x (unsafeTail v)

fold1M' :: (Unbox a, Monad m) => (a -> a -> m a) -> Vector a -> m a
fold1M' f v
  | null v = emptyError
  | otherwise = case at v 0 of (# x #) -> foldM' f x (unsafeTail v)

foldM_ :: (Unbox b, Monad m) => (a -> b -> m a) -> a -> Vector b -> m ()
foldM_ f z v = foldM f z v >> return ()

ifoldM_ :: (Unbox b, Monad m) => (a -> Int -> b -> m a) -> a -> Vector b -> m ()
ifoldM_ f z v = ifoldM f z v >> return ()

foldM'_ :: (Unbox b, Monad m) => (a -> b -> m a) -> a -> Vector b -> m ()
foldM'_ f z v = foldM' f z v >> return ()

ifoldM'_ :: (Unbox b, Monad m) => (a -> Int -> b -> m a) -> a -> Vector b -> m ()
ifoldM'_ f z v = ifoldM' f z v >> return ()

fold1M_ :: (Unbox a, Monad m) => (a -> a -> m a) -> Vector a -> m ()
fold1M_ f v = fold1M f v >> return ()

fold1M'_ :: (Unbox a, Monad m) => (a -> a -> m a) -> Vector a -> m ()
fold1M'_ f v = fold1M' f v >> return ()

-- Scans -----------------------------------------------------------------------------------------
-- The loops count steps from 0. `forward` and `backward` give the index that a step reads.

forward, backward :: Unbox a => Vector a -> Int -> Int
forward _ i = i
backward v i = length v - 1 - i

-- What a scan does with each accumulator.
lazily, strictly :: a -> ()
lazily _ = ()
strictly x = x `seq` ()

-- Writes the accumulator before each element at the index of the element.
prescan :: (Unbox a, Unbox b) => (b -> ()) -> (Vector a -> Int -> Int) -> (b -> a -> b) -> b -> Vector a -> Vector b
prescan eval dir f z v = build (length v) (fill 0 z)
  where
    fill i acc m s = case eval acc of
      ()
        | i >= length v -> s
        | otherwise -> case at v (dir v i) of
            (# x #) -> case writeM m (dir v i) acc s of s1 -> fill (i + 1) (f acc x) m s1

-- Writes the accumulator after each element at the index of the element plus `off`, starting
-- with step `i`. The function gets the index too.
fillPost :: (Unbox a, Unbox b) => (b -> ()) -> (Vector a -> Int -> Int) -> Int -> (Int -> b -> a -> b) -> Vector a -> Int -> b -> MVector s b -> State# s -> State# s
fillPost eval dir off f v = fill
  where
    fill i acc m s = case eval acc of
      ()
        | i >= length v -> s
        | otherwise -> case at v (dir v i) of
            (# x #) ->
              let acc' = f (dir v i) acc x
               in case writeM m (dir v i + off) acc' s of s1 -> fill (i + 1) acc' m s1

postscan :: (Unbox a, Unbox b) => (b -> ()) -> (Vector a -> Int -> Int) -> (b -> a -> b) -> b -> Vector a -> Vector b
postscan eval dir f z v = build (length v) (fillPost eval dir 0 (\_ -> f) v 0 z)

-- The first element is the start.
scan1 :: Unbox a => (a -> ()) -> (Vector a -> Int -> Int) -> (a -> a -> a) -> Vector a -> Vector a
scan1 eval dir f v
  | null v = empty
  | otherwise = case at v (dir v 0) of
      (# x #) -> build (length v) (\m s -> case writeM m (dir v 0) x s of
        s1 -> fillPost eval dir 0 (\_ -> f) v 1 x m s1)

prescanl :: (Unbox b, Unbox a) => (a -> b -> a) -> a -> Vector b -> Vector a
prescanl = prescan lazily forward

postscanl :: (Unbox b, Unbox a) => (a -> b -> a) -> a -> Vector b -> Vector a
postscanl = postscan lazily forward

scanl :: (Unbox b, Unbox a) => (a -> b -> a) -> a -> Vector b -> Vector a
scanl f = iscanl (\_ acc x -> f acc x)

iscanl :: (Unbox b, Unbox a) => (Int -> a -> b -> a) -> a -> Vector b -> Vector a
iscanl f z v =
  build (length v + 1) (\m s -> case writeM m 0 z s of s1 -> fillPost lazily forward 1 f v 0 z m s1)

scanl1 :: Unbox a => (a -> a -> a) -> Vector a -> Vector a
scanl1 = scan1 lazily forward

prescanr :: (Unbox a, Unbox b) => (a -> b -> b) -> b -> Vector a -> Vector b
prescanr f = prescan lazily backward (\acc x -> f x acc)

postscanr :: (Unbox a, Unbox b) => (a -> b -> b) -> b -> Vector a -> Vector b
postscanr f = postscan lazily backward (\acc x -> f x acc)

scanr :: (Unbox a, Unbox b) => (a -> b -> b) -> b -> Vector a -> Vector b
scanr f = iscanr (\_ x acc -> f x acc)

iscanr :: (Unbox a, Unbox b) => (Int -> a -> b -> b) -> b -> Vector a -> Vector b
iscanr f z v = build (n + 1) (\m s -> case writeM m n z s of
  s1 -> fillPost lazily backward 0 (\i acc x -> f i x acc) v 0 z m s1)
  where
    n = length v

scanr1 :: Unbox a => (a -> a -> a) -> Vector a -> Vector a
scanr1 f = scan1 lazily backward (\acc x -> f x acc)

prescanl' :: (Unbox b, Unbox a) => (a -> b -> a) -> a -> Vector b -> Vector a
prescanl' = prescan strictly forward

postscanl' :: (Unbox b, Unbox a) => (a -> b -> a) -> a -> Vector b -> Vector a
postscanl' = postscan strictly forward

-- As in vector, only the start is evaluated.
scanl' :: (Unbox b, Unbox a) => (a -> b -> a) -> a -> Vector b -> Vector a
scanl' f = iscanl' (\_ acc x -> f acc x)

iscanl' :: (Unbox b, Unbox a) => (Int -> a -> b -> a) -> a -> Vector b -> Vector a
iscanl' f z v = z `seq` iscanl f z v

scanl1' :: Unbox a => (a -> a -> a) -> Vector a -> Vector a
scanl1' = scan1 strictly forward

prescanr' :: (Unbox a, Unbox b) => (a -> b -> b) -> b -> Vector a -> Vector b
prescanr' f = prescan strictly backward (\acc x -> f x acc)

postscanr' :: (Unbox a, Unbox b) => (a -> b -> b) -> b -> Vector a -> Vector b
postscanr' f = postscan strictly backward (\acc x -> f x acc)

scanr' :: (Unbox a, Unbox b) => (a -> b -> b) -> b -> Vector a -> Vector b
scanr' f = iscanr' (\_ x acc -> f x acc)

iscanr' :: (Unbox a, Unbox b) => (Int -> a -> b -> b) -> b -> Vector a -> Vector b
iscanr' f z v = z `seq` iscanr f z v

scanr1' :: Unbox a => (a -> a -> a) -> Vector a -> Vector a
scanr1' f = scan1 strictly backward (\acc x -> f x acc)

-- Comparisons and lists -------------------------------------------------------------------------------

eqBy :: (Unbox a, Unbox b) => (a -> b -> Bool) -> Vector a -> Vector b -> Bool
eqBy eq v w = length v == length w && go 0
  where
    go i
      | i >= length v = True
      | otherwise = case at v i of (# x #) -> case at w i of (# y #) -> eq x y && go (i + 1)

cmpBy :: (Unbox a, Unbox b) => (a -> b -> Ordering) -> Vector a -> Vector b -> Ordering
cmpBy cmp v w = go 0
  where
    go i
      | i >= length v = if i >= length w then EQ else LT
      | i >= length w = GT
      | otherwise = case at v i of
          (# x #) -> case at w i of
            (# y #) -> case cmp x y of
              EQ -> go (i + 1)
              r -> r

toList :: Unbox a => Vector a -> [a]
toList = foldr (:) []

fromList :: Unbox a => [a] -> Vector a
fromList xs = fromListN (P.length xs) xs

-- At most `n` elements.
fromListN :: Unbox a => Int -> [a] -> Vector a
fromListN n xs = buildMax n (fill 0 xs)
  where
    fill i ys m s
      | i >= n = (# s, max n 0 #)
      | otherwise = case ys of
          y : r -> case writeM m i y s of s1 -> fill (i + 1) r m s1
          [] -> (# s, i #)

-- Mutable vectors ----------------------------------------------------------------------------------------

create :: Unbox a => (forall s. ST s (MVector s a)) -> Vector a
create act = runST (act >>= unsafeFreeze)

createT :: (Unbox a, Traversable f) => (forall s. ST s (f (MVector s a))) -> f (Vector a)
createT act = runST (act >>= P.mapM unsafeFreeze)

modify :: Unbox a => (forall s. MVector s a -> ST s ()) -> Vector a -> Vector a
modify act v = runST (thaw v >>= \m -> act m >> unsafeFreeze m)

freeze :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> m (Vector a)
freeze m = primitive (\s -> case newM (lengthM m) s of
  (# s1, c #) -> case moveM c m s1 of s2 -> freezeM c s2)

thaw :: (Unbox a, PrimMonad m) => Vector a -> m (MVector (PrimState m) a)
thaw v = primitive (\s -> case newM (length v) s of
  (# s1, m #) -> case copyM m 0 v s1 of s2 -> (# s2, m #))

copy :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> Vector a -> m ()
copy m v
  | lengthM m /= length v = error "length mismatch"
  | otherwise = primitive_ (copyM m 0 v)

-- The result shares the elements.
unsafeFreeze :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> m (Vector a)
unsafeFreeze m = primitive (freezeM m)

unsafeThaw :: (Unbox a, PrimMonad m) => Vector a -> m (MVector (PrimState m) a)
unsafeThaw v = primitive (thawM v)

unsafeCopy :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> Vector a -> m ()
unsafeCopy = copy

-- Instances --------------------------------------------------------------------------------------------

instance (Unbox a, Eq a) => Eq (Vector a) where
  (==) = eqBy (==)

instance (Unbox a, Ord a) => Ord (Vector a) where
  compare = cmpBy compare

instance (Unbox a, Show a) => Show (Vector a) where
  showsPrec _ v = shows (toList v)

instance Unbox a => Semigroup (Vector a) where
  (<>) = (++)
  sconcat (v :| vs) = concat (v : vs)

instance Unbox a => Monoid (Vector a) where
  mempty = empty
  mconcat = concat

instance Unbox a => L.IsList (Vector a) where
  type Item (Vector a) = a
  fromList = fromList
  fromListN = fromListN
  toList = toList

