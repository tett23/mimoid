-- The public names of the modules of vector 0.13.2.0 that ADR 0206 adds after Data.Vector, with their
-- types there.
{-# LANGUAGE FlexibleContexts, RankNTypes #-}
module Main where

import Control.Monad.Primitive (PrimMonad, PrimState)
import Control.Monad.ST (ST)
import qualified Data.Vector as V
import qualified Data.Vector.Mutable as VM

m1 :: PrimMonad m => VM.MVector (PrimState m) a -> V.Vector a -> m ()
m1 = V.copy

m2 :: (forall s. ST s (VM.MVector s a)) -> V.Vector a
m2 = V.create

m3 :: Traversable f => (forall s. ST s (f (VM.MVector s a))) -> f (V.Vector a)
m3 = V.createT

m4 :: PrimMonad m => VM.MVector (PrimState m) a -> m (V.Vector a)
m4 = V.freeze

m5 :: (forall s. VM.MVector s a -> ST s ()) -> V.Vector a -> V.Vector a
m5 = V.modify

m6 :: PrimMonad m => V.Vector a -> m (VM.MVector (PrimState m) a)
m6 = V.thaw

m7 :: PrimMonad m => VM.MVector (PrimState m) a -> V.Vector a -> m ()
m7 = V.unsafeCopy

m8 :: PrimMonad m => VM.MVector (PrimState m) a -> m (V.Vector a)
m8 = V.unsafeFreeze

m9 :: PrimMonad m => V.Vector a -> m (VM.MVector (PrimState m) a)
m9 = V.unsafeThaw

m10 :: PrimMonad m => VM.MVector (PrimState m) a -> m ()
m10 = VM.clear

m11 :: PrimMonad m => VM.MVector (PrimState m) a -> m (VM.MVector (PrimState m) a)
m11 = VM.clone

m12 :: PrimMonad m => VM.MVector (PrimState m) a -> VM.MVector (PrimState m) a -> m ()
m12 = VM.copy

m13 :: Int -> VM.MVector s a -> VM.MVector s a
m13 = VM.drop

m14 :: PrimMonad m => VM.MVector (PrimState m) a -> Int -> a -> m a
m14 = VM.exchange

m15 :: PrimMonad m => (b -> a -> m b) -> b -> VM.MVector (PrimState m) a -> m b
m15 = VM.foldM

m16 :: PrimMonad m => (b -> a -> m b) -> b -> VM.MVector (PrimState m) a -> m b
m16 = VM.foldM'

m17 :: PrimMonad m => (b -> a -> b) -> b -> VM.MVector (PrimState m) a -> m b
m17 = VM.foldl

m18 :: PrimMonad m => (b -> a -> b) -> b -> VM.MVector (PrimState m) a -> m b
m18 = VM.foldl'

m19 :: PrimMonad m => (a -> b -> b) -> b -> VM.MVector (PrimState m) a -> m b
m19 = VM.foldr

m20 :: PrimMonad m => (a -> b -> b) -> b -> VM.MVector (PrimState m) a -> m b
m20 = VM.foldr'

m21 :: PrimMonad m => (a -> b -> m b) -> b -> VM.MVector (PrimState m) a -> m b
m21 = VM.foldrM

m22 :: PrimMonad m => (a -> b -> m b) -> b -> VM.MVector (PrimState m) a -> m b
m22 = VM.foldrM'

m23 :: PrimMonad m => VM.MVector (PrimState m) a -> (a -> m b) -> m ()
m23 = VM.forM_

m24 :: PrimMonad m => Int -> (Int -> a) -> m (VM.MVector (PrimState m) a)
m24 = VM.generate

m25 :: PrimMonad m => Int -> (Int -> m a) -> m (VM.MVector (PrimState m) a)
m25 = VM.generateM

m26 :: PrimMonad m => VM.MVector (PrimState m) a -> Int -> m (VM.MVector (PrimState m) a)
m26 = VM.grow

m27 :: PrimMonad m => (b -> Int -> a -> m b) -> b -> VM.MVector (PrimState m) a -> m b
m27 = VM.ifoldM

m28 :: PrimMonad m => (b -> Int -> a -> m b) -> b -> VM.MVector (PrimState m) a -> m b
m28 = VM.ifoldM'

m29 :: PrimMonad m => (b -> Int -> a -> b) -> b -> VM.MVector (PrimState m) a -> m b
m29 = VM.ifoldl

m30 :: PrimMonad m => (b -> Int -> a -> b) -> b -> VM.MVector (PrimState m) a -> m b
m30 = VM.ifoldl'

m31 :: PrimMonad m => (Int -> a -> b -> b) -> b -> VM.MVector (PrimState m) a -> m b
m31 = VM.ifoldr

m32 :: PrimMonad m => (Int -> a -> b -> b) -> b -> VM.MVector (PrimState m) a -> m b
m32 = VM.ifoldr'

m33 :: PrimMonad m => (Int -> a -> b -> m b) -> b -> VM.MVector (PrimState m) a -> m b
m33 = VM.ifoldrM

m34 :: PrimMonad m => (Int -> a -> b -> m b) -> b -> VM.MVector (PrimState m) a -> m b
m34 = VM.ifoldrM'

m35 :: PrimMonad m => VM.MVector (PrimState m) a -> (Int -> a -> m b) -> m ()
m35 = VM.iforM_

m36 :: PrimMonad m => (Int -> a -> m b) -> VM.MVector (PrimState m) a -> m ()
m36 = VM.imapM_

m37 :: VM.MVector s a -> VM.MVector s a
m37 = VM.init

m38 :: VM.MVector s a -> Int
m38 = VM.length

m39 :: PrimMonad m => (a -> m b) -> VM.MVector (PrimState m) a -> m ()
m39 = VM.mapM_

m40 :: PrimMonad m => VM.MVector (PrimState m) a -> (a -> a) -> Int -> m ()
m40 = VM.modify

m41 :: PrimMonad m => VM.MVector (PrimState m) a -> (a -> m a) -> Int -> m ()
m41 = VM.modifyM

m42 :: PrimMonad m => VM.MVector (PrimState m) a -> VM.MVector (PrimState m) a -> m ()
m42 = VM.move

m43 :: PrimMonad m => Int -> m (VM.MVector (PrimState m) a)
m43 = VM.new

m44 :: (PrimMonad m, Ord e) => VM.MVector (PrimState m) e -> m Bool
m44 = VM.nextPermutation

m45 :: PrimMonad m => (e -> e -> Ordering) -> VM.MVector (PrimState m) e -> m Bool
m45 = VM.nextPermutationBy

m46 :: VM.MVector s a -> Bool
m46 = VM.null

m47 :: VM.MVector s a -> VM.MVector s a -> Bool
m47 = VM.overlaps

m48 :: (PrimMonad m, Ord e) => VM.MVector (PrimState m) e -> m Bool
m48 = VM.prevPermutation

m49 :: PrimMonad m => (e -> e -> Ordering) -> VM.MVector (PrimState m) e -> m Bool
m49 = VM.prevPermutationBy

m50 :: PrimMonad m => VM.MVector (PrimState m) a -> Int -> m a
m50 = VM.read

m51 :: PrimMonad m => VM.MVector (PrimState m) a -> Int -> m (Maybe a)
m51 = VM.readMaybe

m52 :: PrimMonad m => Int -> a -> m (VM.MVector (PrimState m) a)
m52 = VM.replicate

m53 :: PrimMonad m => Int -> m a -> m (VM.MVector (PrimState m) a)
m53 = VM.replicateM

m54 :: PrimMonad m => VM.MVector (PrimState m) a -> a -> m ()
m54 = VM.set

m55 :: Int -> Int -> VM.MVector s a -> VM.MVector s a
m55 = VM.slice

m56 :: Int -> VM.MVector s a -> (VM.MVector s a, VM.MVector s a)
m56 = VM.splitAt

m57 :: PrimMonad m => VM.MVector (PrimState m) a -> Int -> Int -> m ()
m57 = VM.swap

m58 :: VM.MVector s a -> VM.MVector s a
m58 = VM.tail

m59 :: Int -> VM.MVector s a -> VM.MVector s a
m59 = VM.take

m60 :: PrimMonad m => VM.MVector (PrimState m) a -> VM.MVector (PrimState m) a -> m ()
m60 = VM.unsafeCopy

m61 :: Int -> VM.MVector s a -> VM.MVector s a
m61 = VM.unsafeDrop

m62 :: PrimMonad m => VM.MVector (PrimState m) a -> Int -> a -> m a
m62 = VM.unsafeExchange

m63 :: PrimMonad m => VM.MVector (PrimState m) a -> Int -> m (VM.MVector (PrimState m) a)
m63 = VM.unsafeGrow

m64 :: VM.MVector s a -> VM.MVector s a
m64 = VM.unsafeInit

m65 :: PrimMonad m => VM.MVector (PrimState m) a -> (a -> a) -> Int -> m ()
m65 = VM.unsafeModify

m66 :: PrimMonad m => VM.MVector (PrimState m) a -> (a -> m a) -> Int -> m ()
m66 = VM.unsafeModifyM

m67 :: PrimMonad m => VM.MVector (PrimState m) a -> VM.MVector (PrimState m) a -> m ()
m67 = VM.unsafeMove

m68 :: PrimMonad m => Int -> m (VM.MVector (PrimState m) a)
m68 = VM.unsafeNew

m69 :: PrimMonad m => VM.MVector (PrimState m) a -> Int -> m a
m69 = VM.unsafeRead

m70 :: Int -> Int -> VM.MVector s a -> VM.MVector s a
m70 = VM.unsafeSlice

m71 :: PrimMonad m => VM.MVector (PrimState m) a -> Int -> Int -> m ()
m71 = VM.unsafeSwap

m72 :: VM.MVector s a -> VM.MVector s a
m72 = VM.unsafeTail

m73 :: Int -> VM.MVector s a -> VM.MVector s a
m73 = VM.unsafeTake

m74 :: PrimMonad m => VM.MVector (PrimState m) a -> Int -> a -> m ()
m74 = VM.unsafeWrite

m75 :: PrimMonad m => VM.MVector (PrimState m) a -> Int -> a -> m ()
m75 = VM.write

main :: IO ()
main = putStrLn "names"
