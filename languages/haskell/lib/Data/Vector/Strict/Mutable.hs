-- Made by scripts/gen-vector.py from Data/Vector/mutable.hs.in. Do not edit.
{-# LANGUAGE BangPatterns, FlexibleContexts, MagicHash, RankNTypes, UnboxedTuples #-}
-- `Data.Vector.Strict.Mutable` with the names and the results of vector 0.13.2.0 (ADR 0206).
module Data.Vector.Strict.Mutable
  (
  MVector, IOVector, STVector, length, null, slice, init, tail, take, drop, splitAt,
  unsafeSlice, unsafeInit, unsafeTail, unsafeTake, unsafeDrop, overlaps, new, unsafeNew,
  replicate, replicateM, generate, generateM, clone, grow, unsafeGrow, clear, read, readMaybe,
  write, modify, modifyM, swap, exchange, unsafeRead, unsafeWrite, unsafeModify,
  unsafeModifyM, unsafeSwap, unsafeExchange, mapM_, imapM_, forM_, iforM_, foldl, foldl',
  foldM, foldM', foldr, foldr', foldrM, foldrM', ifoldl, ifoldl', ifoldM, ifoldM', ifoldr,
  ifoldr', ifoldrM, ifoldrM', nextPermutation, nextPermutationBy, prevPermutation,
  prevPermutationBy, set, copy, move, unsafeCopy, unsafeMove,
  toLazy, fromLazy,
  PrimMonad, PrimState, RealWorld
  ) where

import Control.Monad.Primitive
import qualified Data.Vector.Internal.Boxed as B
import Data.Vector.Internal.Strict hiding (length, unsafeSlice)
import GHC.Exts (State#)
import Prelude hiding
  ( drop, foldl, foldl', foldr, init, length, mapM_, null, read, replicate, splitAt, tail, take
  , unzip, unzip3, zip, zip3
  )

type IOVector = MVector RealWorld

type STVector s = MVector s

-- Slices share the elements -------------------------------------------------------------

length :: MVector s a -> Int
length = lengthM

null :: MVector s a -> Bool
null m = lengthM m == 0

-- `i + n` could overflow, so the check subtracts.
slice :: Int -> Int -> MVector s a -> MVector s a
slice i n m
  | i >= 0 && n >= 0 && n <= len - i = sliceM i n m
  | otherwise = error ("invalid slice " ++ show (i, n, len))
  where
    len = lengthM m

init :: MVector s a -> MVector s a
init m = slice 0 (lengthM m - 1) m

tail :: MVector s a -> MVector s a
tail m = slice 1 (lengthM m - 1) m

take :: Int -> MVector s a -> MVector s a
take n m = sliceM 0 (min (max n 0) (lengthM m)) m

drop :: Int -> MVector s a -> MVector s a
drop n m = sliceM k (lengthM m - k) m
  where
    k = min (max n 0) (lengthM m)

splitAt :: Int -> MVector s a -> (MVector s a, MVector s a)
splitAt n m = (take n m, drop n m)

unsafeSlice :: Int -> Int -> MVector s a -> MVector s a
unsafeSlice = sliceM

unsafeInit :: MVector s a -> MVector s a
unsafeInit m = sliceM 0 (lengthM m - 1) m

unsafeTail :: MVector s a -> MVector s a
unsafeTail m = sliceM 1 (lengthM m - 1) m

unsafeTake :: Int -> MVector s a -> MVector s a
unsafeTake n = sliceM 0 n

unsafeDrop :: Int -> MVector s a -> MVector s a
unsafeDrop n m = sliceM n (lengthM m - n) m

overlaps :: MVector s a -> MVector s a -> Bool
overlaps = overlapsM

-- Construction --------------------------------------------------------------------------

checkLength :: Int -> a -> a
checkLength n x = if n >= 0 then x else error ("negative length " ++ show n)

new :: PrimMonad m => Int -> m (MVector (PrimState m) a)
new n = checkLength n (primitive (newM n))

unsafeNew :: PrimMonad m => Int -> m (MVector (PrimState m) a)
unsafeNew = new

replicate :: PrimMonad m => Int -> a -> m (MVector (PrimState m) a)
replicate n x = primitive (\s -> case evalElement x of
  () -> case newM (max n 0) s of
    (# s1, m #) -> case setM m x s1 of s2 -> (# s2, m #))

replicateM :: PrimMonad m => Int -> m a -> m (MVector (PrimState m) a)
replicateM n act = generateM n (\_ -> act)

generate :: PrimMonad m => Int -> (Int -> a) -> m (MVector (PrimState m) a)
generate n f = stToPrim (generateM n (\i -> return (f i)))

generateM :: PrimMonad m => Int -> (Int -> m a) -> m (MVector (PrimState m) a)
generateM n f = new (max n 0) >>= \m ->
  let go i
        | i >= n = return m
        | otherwise = f i >>= \x -> unsafeWrite m i x >> go (i + 1)
   in go 0

clone :: PrimMonad m => MVector (PrimState m) a -> m (MVector (PrimState m) a)
clone m = primitive (growM m 0)

grow :: PrimMonad m => MVector (PrimState m) a -> Int -> m (MVector (PrimState m) a)
grow m by = checkLength by (primitive (growM m by))

unsafeGrow :: PrimMonad m => MVector (PrimState m) a -> Int -> m (MVector (PrimState m) a)
unsafeGrow = grow

-- A copy with room for `by` more elements.
growM :: MVector s a -> Int -> State# s -> (# State# s, MVector s a #)
growM m by s = case newM (n + by) s of
  (# s1, c #) -> case moveM (sliceM 0 n c) m s1 of s2 -> (# s2, c #)
  where
    n = lengthM m

clear :: PrimMonad m => MVector (PrimState m) a -> m ()
clear m = primitive_ (clearM m)

-- Elements ------------------------------------------------------------------------------

checkIndex :: Int -> MVector s a -> b -> b
checkIndex i m x
  | i >= 0 && i < lengthM m = x
  | otherwise = error ("index out of bounds " ++ show (i, lengthM m))
{-# INLINE checkIndex #-}

read :: PrimMonad m => MVector (PrimState m) a -> Int -> m a
read m i = checkIndex i m (unsafeRead m i)
{-# INLINE read #-}

readMaybe :: PrimMonad m => MVector (PrimState m) a -> Int -> m (Maybe a)
readMaybe m i
  | i >= 0 && i < lengthM m = fmap Just (unsafeRead m i)
  | otherwise = return Nothing

write :: PrimMonad m => MVector (PrimState m) a -> Int -> a -> m ()
write m i x = checkIndex i m (unsafeWrite m i x)
{-# INLINE write #-}

modify :: PrimMonad m => MVector (PrimState m) a -> (a -> a) -> Int -> m ()
modify m f i = checkIndex i m (unsafeModify m f i)

modifyM :: PrimMonad m => MVector (PrimState m) a -> (a -> m a) -> Int -> m ()
modifyM m f i = checkIndex i m (unsafeModifyM m f i)

swap :: PrimMonad m => MVector (PrimState m) a -> Int -> Int -> m ()
swap m i j = checkIndex i m (checkIndex j m (unsafeSwap m i j))

exchange :: PrimMonad m => MVector (PrimState m) a -> Int -> a -> m a
exchange m i x = checkIndex i m (unsafeExchange m i x)

unsafeRead :: PrimMonad m => MVector (PrimState m) a -> Int -> m a
unsafeRead m i = primitive (readM m i)
{-# INLINE unsafeRead #-}

unsafeWrite :: PrimMonad m => MVector (PrimState m) a -> Int -> a -> m ()
unsafeWrite m i x = primitive_ (writeM m i x)
{-# INLINE unsafeWrite #-}

unsafeModify :: PrimMonad m => MVector (PrimState m) a -> (a -> a) -> Int -> m ()
unsafeModify m f i = primitive_ (\s -> case readM m i s of (# s1, x #) -> writeM m i (f x) s1)

unsafeModifyM :: PrimMonad m => MVector (PrimState m) a -> (a -> m a) -> Int -> m ()
unsafeModifyM m f i = unsafeRead m i >>= \x -> f x >>= \y -> unsafeWrite m i y

unsafeSwap :: PrimMonad m => MVector (PrimState m) a -> Int -> Int -> m ()
unsafeSwap m i j = primitive_ (\s -> case readM m i s of
  (# s1, x #) -> case readM m j s1 of
    (# s2, y #) -> case writeM m i y s2 of s3 -> writeM m j x s3)

unsafeExchange :: PrimMonad m => MVector (PrimState m) a -> Int -> a -> m a
unsafeExchange m i x = primitive (\s -> case readM m i s of
  (# s1, y #) -> case writeM m i x s1 of s2 -> (# s2, y #))

-- Folds ---------------------------------------------------------------------------------

mapM_ :: PrimMonad m => (a -> m b) -> MVector (PrimState m) a -> m ()
mapM_ f = imapM_ (\_ x -> f x)

imapM_ :: PrimMonad m => (Int -> a -> m b) -> MVector (PrimState m) a -> m ()
imapM_ f m = go 0
  where
    go i
      | i >= lengthM m = return ()
      | otherwise = unsafeRead m i >>= \x -> f i x >> go (i + 1)

forM_ :: PrimMonad m => MVector (PrimState m) a -> (a -> m b) -> m ()
forM_ m f = mapM_ f m

iforM_ :: PrimMonad m => MVector (PrimState m) a -> (Int -> a -> m b) -> m ()
iforM_ m f = imapM_ f m

foldl :: PrimMonad m => (b -> a -> b) -> b -> MVector (PrimState m) a -> m b
foldl f = ifoldl (\acc _ x -> f acc x)

foldl' :: PrimMonad m => (b -> a -> b) -> b -> MVector (PrimState m) a -> m b
foldl' f = ifoldl' (\acc _ x -> f acc x)

ifoldl :: PrimMonad m => (b -> Int -> a -> b) -> b -> MVector (PrimState m) a -> m b
ifoldl f z m = stToPrim (ifoldM (\acc i x -> return (f acc i x)) z m)

ifoldl' :: PrimMonad m => (b -> Int -> a -> b) -> b -> MVector (PrimState m) a -> m b
ifoldl' f z m = stToPrim (ifoldM' (\acc i x -> return (f acc i x)) z m)

foldr :: PrimMonad m => (a -> b -> b) -> b -> MVector (PrimState m) a -> m b
foldr f = ifoldr (\_ x acc -> f x acc)

foldr' :: PrimMonad m => (a -> b -> b) -> b -> MVector (PrimState m) a -> m b
foldr' f = ifoldr' (\_ x acc -> f x acc)

ifoldr :: PrimMonad m => (Int -> a -> b -> b) -> b -> MVector (PrimState m) a -> m b
ifoldr f z m = stToPrim (ifoldrM (\i x acc -> return (f i x acc)) z m)

ifoldr' :: PrimMonad m => (Int -> a -> b -> b) -> b -> MVector (PrimState m) a -> m b
ifoldr' f z m = stToPrim (ifoldrM' (\i x acc -> return (f i x acc)) z m)

foldM :: PrimMonad m => (b -> a -> m b) -> b -> MVector (PrimState m) a -> m b
foldM f = ifoldM (\acc _ x -> f acc x)

foldM' :: PrimMonad m => (b -> a -> m b) -> b -> MVector (PrimState m) a -> m b
foldM' f = ifoldM' (\acc _ x -> f acc x)

ifoldM :: PrimMonad m => (b -> Int -> a -> m b) -> b -> MVector (PrimState m) a -> m b
ifoldM f z m = go 0 z
  where
    go i acc
      | i >= lengthM m = return acc
      | otherwise = unsafeRead m i >>= \x -> f acc i x >>= go (i + 1)

ifoldM' :: PrimMonad m => (b -> Int -> a -> m b) -> b -> MVector (PrimState m) a -> m b
ifoldM' f z m = go 0 z
  where
    go i !acc
      | i >= lengthM m = return acc
      | otherwise = unsafeRead m i >>= \x -> f acc i x >>= go (i + 1)

foldrM :: PrimMonad m => (a -> b -> m b) -> b -> MVector (PrimState m) a -> m b
foldrM f = ifoldrM (\_ x acc -> f x acc)

foldrM' :: PrimMonad m => (a -> b -> m b) -> b -> MVector (PrimState m) a -> m b
foldrM' f = ifoldrM' (\_ x acc -> f x acc)

ifoldrM :: PrimMonad m => (Int -> a -> b -> m b) -> b -> MVector (PrimState m) a -> m b
ifoldrM f z m = go (lengthM m - 1) z
  where
    go i acc
      | i < 0 = return acc
      | otherwise = unsafeRead m i >>= \x -> f i x acc >>= go (i - 1)

ifoldrM' :: PrimMonad m => (Int -> a -> b -> m b) -> b -> MVector (PrimState m) a -> m b
ifoldrM' f z m = go (lengthM m - 1) z
  where
    go i !acc
      | i < 0 = return acc
      | otherwise = unsafeRead m i >>= \x -> f i x acc >>= go (i - 1)

-- Permutations --------------------------------------------------------------------------

nextPermutation :: (PrimMonad m, Ord a) => MVector (PrimState m) a -> m Bool
nextPermutation = permute (<)

nextPermutationBy :: PrimMonad m => (a -> a -> Ordering) -> MVector (PrimState m) a -> m Bool
nextPermutationBy cmp = permute (\x y -> cmp x y == LT)

prevPermutation :: (PrimMonad m, Ord a) => MVector (PrimState m) a -> m Bool
prevPermutation = permute (>)

prevPermutationBy :: PrimMonad m => (a -> a -> Ordering) -> MVector (PrimState m) a -> m Bool
prevPermutationBy cmp = permute (\x y -> cmp x y == GT)

-- Finds the last element `x` that is less than the one after it, swaps it with the last element
-- that it is less than, and reverses what follows. Returns False, without a change, if there is
-- no such element.
permute :: PrimMonad m => (a -> a -> Bool) -> MVector (PrimState m) a -> m Bool
permute lt m
  | n < 2 = return False
  | otherwise = unsafeRead m (n - 1) >>= descend (n - 2)
  where
    n = lengthM m
    descend i !y
      | i < 0 = return False
      | otherwise = unsafeRead m i >>= \x ->
          if x `lt` y then ascend x (n - 1) >>= \j -> unsafeSwap m i j >> flipAll (i + 1) (n - 1) else descend (i - 1) x
    ascend x j = unsafeRead m j >>= \y -> if x `lt` y then return j else ascend x (j - 1)
    flipAll i j
      | i < j = unsafeSwap m i j >> flipAll (i + 1) (j - 1)
      | otherwise = return True

-- Whole vectors -------------------------------------------------------------------------

set :: PrimMonad m => MVector (PrimState m) a -> a -> m ()
set m x = primitive_ (setM m x)

setM :: MVector s a -> a -> State# s -> State# s
setM m x = go 0
  where
    go i s
      | i >= lengthM m = s
      | otherwise = case writeM m i x s of s1 -> go (i + 1) s1

copy :: PrimMonad m => MVector (PrimState m) a -> MVector (PrimState m) a -> m ()
copy to from
  | overlapsM to from = error "overlapping vectors"
  | otherwise = move to from

move :: PrimMonad m => MVector (PrimState m) a -> MVector (PrimState m) a -> m ()
move to from
  | lengthM to /= lengthM from = error "length mismatch"
  | otherwise = primitive_ (moveM to from)

unsafeCopy :: PrimMonad m => MVector (PrimState m) a -> MVector (PrimState m) a -> m ()
unsafeCopy = move

unsafeMove :: PrimMonad m => MVector (PrimState m) a -> MVector (PrimState m) a -> m ()
unsafeMove = move

-- Conversions ---------------------------------------------------------------------------

toLazy :: MVector s a -> B.MVector s a
toLazy (MVector m) = m

-- Evaluates the elements. The result is the same vector.
fromLazy :: PrimMonad m => B.MVector (PrimState m) a -> m (MVector (PrimState m) a)
fromLazy m = foldM' (\_ x -> x `seq` return ()) () (MVector m) >> return (MVector m)
