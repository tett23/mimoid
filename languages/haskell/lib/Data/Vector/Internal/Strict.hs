{-# LANGUAGE MagicHash, UnboxedTuples #-}
-- How `Data.Vector.Strict` and `Data.Vector.Strict.Mutable` keep their elements (ADR 0206): as the
-- lazy ones do, but every write evaluates the element first.
module Data.Vector.Internal.Strict where

import qualified Data.Vector.Internal.Boxed as B
import GHC.Exts (State#)

newtype Vector a = Vector (B.Vector a)

newtype MVector s a = MVector (B.MVector s a)

evalElement :: a -> ()
evalElement x = x `seq` ()
{-# INLINE evalElement #-}

newM :: Int -> State# s -> (# State# s, MVector s a #)
newM n s = case B.newM n s of (# s1, m #) -> (# s1, MVector m #)

readM :: MVector s a -> Int -> State# s -> (# State# s, a #)
readM (MVector m) = B.readM m
{-# INLINE readM #-}

writeM :: MVector s a -> Int -> a -> State# s -> State# s
writeM (MVector m) i x s = x `seq` B.writeM m i x s
{-# INLINE writeM #-}

lengthM :: MVector s a -> Int
lengthM (MVector m) = B.lengthM m

sliceM :: Int -> Int -> MVector s a -> MVector s a
sliceM i n (MVector m) = MVector (B.sliceM i n m)

overlapsM :: MVector s a -> MVector s a -> Bool
overlapsM (MVector m) (MVector n) = B.overlapsM m n

moveM :: MVector s a -> MVector s a -> State# s -> State# s
moveM (MVector m) (MVector n) = B.moveM m n

clearM :: MVector s a -> State# s -> State# s
clearM (MVector m) = B.clearM m

freezeM :: MVector s a -> State# s -> (# State# s, Vector a #)
freezeM (MVector m) s = case B.freezeM m s of (# s1, v #) -> (# s1, Vector v #)

thawM :: Vector a -> State# s -> (# State# s, MVector s a #)
thawM (Vector v) s = case B.thawM v s of (# s1, m #) -> (# s1, MVector m #)

copyM :: MVector s a -> Int -> Vector a -> State# s -> State# s
copyM (MVector m) i (Vector v) = B.copyM m i v

at :: Vector a -> Int -> (# a #)
at (Vector v) i = B.at v i
{-# INLINE at #-}

length :: Vector a -> Int
length (Vector v) = B.length v

unsafeSlice :: Int -> Int -> Vector a -> Vector a
unsafeSlice i n (Vector v) = Vector (B.unsafeSlice i n v)
