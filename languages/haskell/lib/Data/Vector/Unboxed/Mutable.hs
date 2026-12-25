-- Made by scripts/gen-vector.py from Data/Vector/mutable.hs.in. Do not edit.
{-# LANGUAGE BangPatterns, FlexibleContexts, MagicHash, RankNTypes, UnboxedTuples #-}
-- `Data.Vector.Unboxed.Mutable` with the names and the results of vector 0.13.2.0 (ADR 0206).
module Data.Vector.Unboxed.Mutable
  (
  MVector, IOVector, STVector, length, null, slice, init, tail, take, drop, splitAt,
  unsafeSlice, unsafeInit, unsafeTail, unsafeTake, unsafeDrop, overlaps, new, unsafeNew,
  replicate, replicateM, generate, generateM, clone, grow, unsafeGrow, clear, read, readMaybe,
  write, modify, modifyM, swap, exchange, unsafeRead, unsafeWrite, unsafeModify,
  unsafeModifyM, unsafeSwap, unsafeExchange, mapM_, imapM_, forM_, iforM_, foldl, foldl',
  foldM, foldM', foldr, foldr', foldrM, foldrM', ifoldl, ifoldl', ifoldM, ifoldM', ifoldr,
  ifoldr', ifoldrM, ifoldrM', nextPermutation, nextPermutationBy, prevPermutation,
  prevPermutationBy, set, copy, move, unsafeCopy, unsafeMove,
  Unbox, zip, zip3, zip4, zip5, zip6, unzip, unzip3, unzip4, unzip5, unzip6,
  PrimMonad, PrimState, RealWorld
  ) where

import Control.Monad.Primitive
import Data.Vector.Internal.Unboxed hiding (length, unsafeSlice)
import GHC.Exts (State#)
import Prelude hiding
  ( drop, foldl, foldl', foldr, init, length, mapM_, null, read, replicate, splitAt, tail, take
  , unzip, unzip3, zip, zip3
  )

type IOVector = MVector RealWorld

type STVector s = MVector s

-- Slices share the elements -------------------------------------------------------------

length :: Unbox a => MVector s a -> Int
length = lengthM

null :: Unbox a => MVector s a -> Bool
null m = lengthM m == 0

-- `i + n` could overflow, so the check subtracts.
slice :: Unbox a => Int -> Int -> MVector s a -> MVector s a
slice i n m
  | i >= 0 && n >= 0 && n <= len - i = sliceM i n m
  | otherwise = error ("invalid slice " ++ show (i, n, len))
  where
    len = lengthM m

init :: Unbox a => MVector s a -> MVector s a
init m = slice 0 (lengthM m - 1) m

tail :: Unbox a => MVector s a -> MVector s a
tail m = slice 1 (lengthM m - 1) m

take :: Unbox a => Int -> MVector s a -> MVector s a
take n m = sliceM 0 (min (max n 0) (lengthM m)) m

drop :: Unbox a => Int -> MVector s a -> MVector s a
drop n m = sliceM k (lengthM m - k) m
  where
    k = min (max n 0) (lengthM m)

splitAt :: Unbox a => Int -> MVector s a -> (MVector s a, MVector s a)
splitAt n m = (take n m, drop n m)

unsafeSlice :: Unbox a => Int -> Int -> MVector s a -> MVector s a
unsafeSlice = sliceM

unsafeInit :: Unbox a => MVector s a -> MVector s a
unsafeInit m = sliceM 0 (lengthM m - 1) m

unsafeTail :: Unbox a => MVector s a -> MVector s a
unsafeTail m = sliceM 1 (lengthM m - 1) m

unsafeTake :: Unbox a => Int -> MVector s a -> MVector s a
unsafeTake n = sliceM 0 n

unsafeDrop :: Unbox a => Int -> MVector s a -> MVector s a
unsafeDrop n m = sliceM n (lengthM m - n) m

overlaps :: Unbox a => MVector s a -> MVector s a -> Bool
overlaps = overlapsM

-- Construction --------------------------------------------------------------------------

checkLength :: Int -> a -> a
checkLength n x = if n >= 0 then x else error ("negative length " ++ show n)

new :: (Unbox a, PrimMonad m) => Int -> m (MVector (PrimState m) a)
new n = checkLength n (primitive (newM n))

unsafeNew :: (Unbox a, PrimMonad m) => Int -> m (MVector (PrimState m) a)
unsafeNew = new

replicate :: (Unbox a, PrimMonad m) => Int -> a -> m (MVector (PrimState m) a)
replicate n x = primitive (\s -> case evalElement x of
  () -> case newM (max n 0) s of
    (# s1, m #) -> case setM m x s1 of s2 -> (# s2, m #))

replicateM :: (Unbox a, PrimMonad m) => Int -> m a -> m (MVector (PrimState m) a)
replicateM n act = generateM n (\_ -> act)

generate :: (Unbox a, PrimMonad m) => Int -> (Int -> a) -> m (MVector (PrimState m) a)
generate n f = stToPrim (generateM n (\i -> return (f i)))

generateM :: (Unbox a, PrimMonad m) => Int -> (Int -> m a) -> m (MVector (PrimState m) a)
generateM n f = new (max n 0) >>= \m ->
  let go i
        | i >= n = return m
        | otherwise = f i >>= \x -> unsafeWrite m i x >> go (i + 1)
   in go 0

clone :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> m (MVector (PrimState m) a)
clone m = primitive (growM m 0)

grow :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> Int -> m (MVector (PrimState m) a)
grow m by = checkLength by (primitive (growM m by))

unsafeGrow :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> Int -> m (MVector (PrimState m) a)
unsafeGrow = grow

-- A copy with room for `by` more elements.
growM :: Unbox a => MVector s a -> Int -> State# s -> (# State# s, MVector s a #)
growM m by s = case newM (n + by) s of
  (# s1, c #) -> case moveM (sliceM 0 n c) m s1 of s2 -> (# s2, c #)
  where
    n = lengthM m

clear :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> m ()
clear m = primitive_ (clearM m)

-- Elements ------------------------------------------------------------------------------

checkIndex :: Unbox a => Int -> MVector s a -> b -> b
checkIndex i m x
  | i >= 0 && i < lengthM m = x
  | otherwise = error ("index out of bounds " ++ show (i, lengthM m))
{-# INLINE checkIndex #-}

read :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> Int -> m a
read m i = checkIndex i m (unsafeRead m i)
{-# INLINE read #-}

readMaybe :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> Int -> m (Maybe a)
readMaybe m i
  | i >= 0 && i < lengthM m = fmap Just (unsafeRead m i)
  | otherwise = return Nothing

write :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> Int -> a -> m ()
write m i x = checkIndex i m (unsafeWrite m i x)
{-# INLINE write #-}

modify :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> (a -> a) -> Int -> m ()
modify m f i = checkIndex i m (unsafeModify m f i)

modifyM :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> (a -> m a) -> Int -> m ()
modifyM m f i = checkIndex i m (unsafeModifyM m f i)

swap :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> Int -> Int -> m ()
swap m i j = checkIndex i m (checkIndex j m (unsafeSwap m i j))

exchange :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> Int -> a -> m a
exchange m i x = checkIndex i m (unsafeExchange m i x)

unsafeRead :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> Int -> m a
unsafeRead m i = primitive (readM m i)
{-# INLINE unsafeRead #-}

unsafeWrite :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> Int -> a -> m ()
unsafeWrite m i x = primitive_ (writeM m i x)
{-# INLINE unsafeWrite #-}

unsafeModify :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> (a -> a) -> Int -> m ()
unsafeModify m f i = primitive_ (\s -> case readM m i s of (# s1, x #) -> writeM m i (f x) s1)

unsafeModifyM :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> (a -> m a) -> Int -> m ()
unsafeModifyM m f i = unsafeRead m i >>= \x -> f x >>= \y -> unsafeWrite m i y

unsafeSwap :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> Int -> Int -> m ()
unsafeSwap m i j = primitive_ (\s -> case readM m i s of
  (# s1, x #) -> case readM m j s1 of
    (# s2, y #) -> case writeM m i y s2 of s3 -> writeM m j x s3)

unsafeExchange :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> Int -> a -> m a
unsafeExchange m i x = primitive (\s -> case readM m i s of
  (# s1, y #) -> case writeM m i x s1 of s2 -> (# s2, y #))

-- Folds ---------------------------------------------------------------------------------

mapM_ :: (Unbox a, PrimMonad m) => (a -> m b) -> MVector (PrimState m) a -> m ()
mapM_ f = imapM_ (\_ x -> f x)

imapM_ :: (Unbox a, PrimMonad m) => (Int -> a -> m b) -> MVector (PrimState m) a -> m ()
imapM_ f m = go 0
  where
    go i
      | i >= lengthM m = return ()
      | otherwise = unsafeRead m i >>= \x -> f i x >> go (i + 1)

forM_ :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> (a -> m b) -> m ()
forM_ m f = mapM_ f m

iforM_ :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> (Int -> a -> m b) -> m ()
iforM_ m f = imapM_ f m

foldl :: (Unbox a, PrimMonad m) => (b -> a -> b) -> b -> MVector (PrimState m) a -> m b
foldl f = ifoldl (\acc _ x -> f acc x)

foldl' :: (Unbox a, PrimMonad m) => (b -> a -> b) -> b -> MVector (PrimState m) a -> m b
foldl' f = ifoldl' (\acc _ x -> f acc x)

ifoldl :: (Unbox a, PrimMonad m) => (b -> Int -> a -> b) -> b -> MVector (PrimState m) a -> m b
ifoldl f z m = stToPrim (ifoldM (\acc i x -> return (f acc i x)) z m)

ifoldl' :: (Unbox a, PrimMonad m) => (b -> Int -> a -> b) -> b -> MVector (PrimState m) a -> m b
ifoldl' f z m = stToPrim (ifoldM' (\acc i x -> return (f acc i x)) z m)

foldr :: (Unbox a, PrimMonad m) => (a -> b -> b) -> b -> MVector (PrimState m) a -> m b
foldr f = ifoldr (\_ x acc -> f x acc)

foldr' :: (Unbox a, PrimMonad m) => (a -> b -> b) -> b -> MVector (PrimState m) a -> m b
foldr' f = ifoldr' (\_ x acc -> f x acc)

ifoldr :: (Unbox a, PrimMonad m) => (Int -> a -> b -> b) -> b -> MVector (PrimState m) a -> m b
ifoldr f z m = stToPrim (ifoldrM (\i x acc -> return (f i x acc)) z m)

ifoldr' :: (Unbox a, PrimMonad m) => (Int -> a -> b -> b) -> b -> MVector (PrimState m) a -> m b
ifoldr' f z m = stToPrim (ifoldrM' (\i x acc -> return (f i x acc)) z m)

foldM :: (Unbox a, PrimMonad m) => (b -> a -> m b) -> b -> MVector (PrimState m) a -> m b
foldM f = ifoldM (\acc _ x -> f acc x)

foldM' :: (Unbox a, PrimMonad m) => (b -> a -> m b) -> b -> MVector (PrimState m) a -> m b
foldM' f = ifoldM' (\acc _ x -> f acc x)

ifoldM :: (Unbox a, PrimMonad m) => (b -> Int -> a -> m b) -> b -> MVector (PrimState m) a -> m b
ifoldM f z m = go 0 z
  where
    go i acc
      | i >= lengthM m = return acc
      | otherwise = unsafeRead m i >>= \x -> f acc i x >>= go (i + 1)

ifoldM' :: (Unbox a, PrimMonad m) => (b -> Int -> a -> m b) -> b -> MVector (PrimState m) a -> m b
ifoldM' f z m = go 0 z
  where
    go i !acc
      | i >= lengthM m = return acc
      | otherwise = unsafeRead m i >>= \x -> f acc i x >>= go (i + 1)

foldrM :: (Unbox a, PrimMonad m) => (a -> b -> m b) -> b -> MVector (PrimState m) a -> m b
foldrM f = ifoldrM (\_ x acc -> f x acc)

foldrM' :: (Unbox a, PrimMonad m) => (a -> b -> m b) -> b -> MVector (PrimState m) a -> m b
foldrM' f = ifoldrM' (\_ x acc -> f x acc)

ifoldrM :: (Unbox a, PrimMonad m) => (Int -> a -> b -> m b) -> b -> MVector (PrimState m) a -> m b
ifoldrM f z m = go (lengthM m - 1) z
  where
    go i acc
      | i < 0 = return acc
      | otherwise = unsafeRead m i >>= \x -> f i x acc >>= go (i - 1)

ifoldrM' :: (Unbox a, PrimMonad m) => (Int -> a -> b -> m b) -> b -> MVector (PrimState m) a -> m b
ifoldrM' f z m = go (lengthM m - 1) z
  where
    go i !acc
      | i < 0 = return acc
      | otherwise = unsafeRead m i >>= \x -> f i x acc >>= go (i - 1)

-- Permutations --------------------------------------------------------------------------

nextPermutation :: (Unbox a, PrimMonad m, Ord a) => MVector (PrimState m) a -> m Bool
nextPermutation = permute (<)

nextPermutationBy :: (Unbox a, PrimMonad m) => (a -> a -> Ordering) -> MVector (PrimState m) a -> m Bool
nextPermutationBy cmp = permute (\x y -> cmp x y == LT)

prevPermutation :: (Unbox a, PrimMonad m, Ord a) => MVector (PrimState m) a -> m Bool
prevPermutation = permute (>)

prevPermutationBy :: (Unbox a, PrimMonad m) => (a -> a -> Ordering) -> MVector (PrimState m) a -> m Bool
prevPermutationBy cmp = permute (\x y -> cmp x y == GT)

-- Finds the last element `x` that is less than the one after it, swaps it with the last element
-- that it is less than, and reverses what follows. Returns False, without a change, if there is
-- no such element.
permute :: (Unbox a, PrimMonad m) => (a -> a -> Bool) -> MVector (PrimState m) a -> m Bool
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

set :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> a -> m ()
set m x = primitive_ (setM m x)

setM :: Unbox a => MVector s a -> a -> State# s -> State# s
setM m x = go 0
  where
    go i s
      | i >= lengthM m = s
      | otherwise = case writeM m i x s of s1 -> go (i + 1) s1

copy :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> MVector (PrimState m) a -> m ()
copy to from
  | overlapsM to from = error "overlapping vectors"
  | otherwise = move to from

move :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> MVector (PrimState m) a -> m ()
move to from
  | lengthM to /= lengthM from = error "length mismatch"
  | otherwise = primitive_ (moveM to from)

unsafeCopy :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> MVector (PrimState m) a -> m ()
unsafeCopy = move

unsafeMove :: (Unbox a, PrimMonad m) => MVector (PrimState m) a -> MVector (PrimState m) a -> m ()
unsafeMove = move

-- Pairs ---------------------------------------------------------------------------------
-- These share the elements. A tuple of more than two parts is kept as a pair of its first part
-- and the rest.

zip :: (Unbox a, Unbox b) => MVector s a -> MVector s b -> MVector s (a, b)
zip = zipM

zip3 :: (Unbox a, Unbox b, Unbox c) => MVector s a -> MVector s b -> MVector s c -> MVector s (a, b, c)
zip3 a b c = outerM from3 (zipM a (zipM b c))

zip4 :: (Unbox a, Unbox b, Unbox c, Unbox d) => MVector s a -> MVector s b -> MVector s c -> MVector s d -> MVector s (a, b, c, d)
zip4 a b c d = outerM from4 (zipM a (zip3 b c d))

zip5 :: (Unbox a, Unbox b, Unbox c, Unbox d, Unbox e) => MVector s a -> MVector s b -> MVector s c -> MVector s d -> MVector s e -> MVector s (a, b, c, d, e)
zip5 a b c d e = outerM from5 (zipM a (zip4 b c d e))

zip6 :: (Unbox a, Unbox b, Unbox c, Unbox d, Unbox e, Unbox f) => MVector s a -> MVector s b -> MVector s c -> MVector s d -> MVector s e -> MVector s f -> MVector s (a, b, c, d, e, f)
zip6 a b c d e f = outerM from6 (zipM a (zip5 b c d e f))

unzip :: (Unbox a, Unbox b) => MVector s (a, b) -> (MVector s a, MVector s b)
unzip = unzipM

unzip3 :: (Unbox a, Unbox b, Unbox c) => MVector s (a, b, c) -> (MVector s a, MVector s b, MVector s c)
unzip3 m = case unzipM (innerM from3 m) of
  (a, r) -> case unzipM r of (b, c) -> (a, b, c)

unzip4 :: (Unbox a, Unbox b, Unbox c, Unbox d) => MVector s (a, b, c, d) -> (MVector s a, MVector s b, MVector s c, MVector s d)
unzip4 m = case unzipM (innerM from4 m) of
  (a, r) -> case unzip3 r of (b, c, d) -> (a, b, c, d)

unzip5 :: (Unbox a, Unbox b, Unbox c, Unbox d, Unbox e) => MVector s (a, b, c, d, e) -> (MVector s a, MVector s b, MVector s c, MVector s d, MVector s e)
unzip5 m = case unzipM (innerM from5 m) of
  (a, r) -> case unzip4 r of (b, c, d, e) -> (a, b, c, d, e)

unzip6 :: (Unbox a, Unbox b, Unbox c, Unbox d, Unbox e, Unbox f) => MVector s (a, b, c, d, e, f) -> (MVector s a, MVector s b, MVector s c, MVector s d, MVector s e, MVector s f)
unzip6 m = case unzipM (innerM from6 m) of
  (a, r) -> case unzip5 r of (b, c, d, e, f) -> (a, b, c, d, e, f)
