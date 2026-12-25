-- The public names of the modules of vector 0.13.2.0 that ADR 0206 adds after Data.Vector, with their
-- types there.
{-# LANGUAGE FlexibleContexts, RankNTypes #-}
module Main where

import Control.Monad.Primitive (PrimMonad, PrimState)
import Control.Monad.ST (ST)
import qualified Data.Vector as V
import qualified Data.Vector.Mutable as VM
import qualified Data.Vector.Strict as S
import qualified Data.Vector.Strict.Mutable as SM
import qualified Data.Vector.Unboxed as U
import qualified Data.Vector.Unboxed.Mutable as UM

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

m76 :: S.Vector a -> Int -> a
m76 = (S.!)

m77 :: S.Vector a -> Int -> Maybe a
m77 = (S.!?)

m78 :: S.Vector a -> S.Vector a -> S.Vector a
m78 = (S.++)

m79 :: S.Vector a -> [(Int, a)] -> S.Vector a
m79 = (S.//)

m80 :: (a -> b -> a) -> S.Vector a -> [(Int, b)] -> S.Vector a
m80 = S.accum

m81 :: (a -> b -> a) -> S.Vector a -> S.Vector (Int, b) -> S.Vector a
m81 = S.accumulate

m82 :: (a -> b -> a) -> S.Vector a -> S.Vector Int -> S.Vector b -> S.Vector a
m82 = S.accumulate_

m83 :: (a -> Bool) -> S.Vector a -> Bool
m83 = S.all

m84 :: S.Vector Bool -> Bool
m84 = S.and

m85 :: (a -> Bool) -> S.Vector a -> Bool
m85 = S.any

m86 :: S.Vector a -> S.Vector Int -> S.Vector a
m86 = S.backpermute

m87 :: (a -> Bool) -> S.Vector a -> (S.Vector a, S.Vector a)
m87 = S.break

m88 :: (a -> Bool) -> S.Vector a -> (S.Vector a, S.Vector a)
m88 = S.breakR

m89 :: S.Vector (Maybe a) -> S.Vector a
m89 = S.catMaybes

m90 :: (a -> b -> Ordering) -> S.Vector a -> S.Vector b -> Ordering
m90 = S.cmpBy

m91 :: [S.Vector a] -> S.Vector a
m91 = S.concat

m92 :: (a -> S.Vector b) -> S.Vector a -> S.Vector b
m92 = S.concatMap

m93 :: a -> S.Vector a -> S.Vector a
m93 = S.cons

m94 :: Int -> (S.Vector a -> a) -> S.Vector a
m94 = S.constructN

m95 :: Int -> (S.Vector a -> a) -> S.Vector a
m95 = S.constructrN

m96 :: PrimMonad m => SM.MVector (PrimState m) a -> S.Vector a -> m ()
m96 = S.copy

m97 :: (forall s. ST s (SM.MVector s a)) -> S.Vector a
m97 = S.create

m98 :: Traversable f => (forall s. ST s (f (SM.MVector s a))) -> f (S.Vector a)
m98 = S.createT

m99 :: Int -> S.Vector a -> S.Vector a
m99 = S.drop

m100 :: (a -> Bool) -> S.Vector a -> S.Vector a
m100 = S.dropWhile

m101 :: Eq a => a -> S.Vector a -> Bool
m101 = S.elem

m102 :: Eq a => a -> S.Vector a -> Maybe Int
m102 = S.elemIndex

m103 :: Eq a => a -> S.Vector a -> S.Vector Int
m103 = S.elemIndices

m104 :: S.Vector a
m104 = S.empty

m105 :: Num a => a -> Int -> S.Vector a
m105 = S.enumFromN

m106 :: Num a => a -> a -> Int -> S.Vector a
m106 = S.enumFromStepN

m107 :: Enum a => a -> a -> a -> S.Vector a
m107 = S.enumFromThenTo

m108 :: Enum a => a -> a -> S.Vector a
m108 = S.enumFromTo

m109 :: (a -> b -> Bool) -> S.Vector a -> S.Vector b -> Bool
m109 = S.eqBy

m110 :: (a -> Bool) -> S.Vector a -> S.Vector a
m110 = S.filter

m111 :: Monad m => (a -> m Bool) -> S.Vector a -> m (S.Vector a)
m111 = S.filterM

m112 :: (a -> Bool) -> S.Vector a -> Maybe a
m112 = S.find

m113 :: (a -> Bool) -> S.Vector a -> Maybe Int
m113 = S.findIndex

m114 :: (a -> Bool) -> S.Vector a -> Maybe Int
m114 = S.findIndexR

m115 :: (a -> Bool) -> S.Vector a -> S.Vector Int
m115 = S.findIndices

m116 :: Monad m => (a -> a -> m a) -> S.Vector a -> m a
m116 = S.fold1M

m117 :: Monad m => (a -> a -> m a) -> S.Vector a -> m a
m117 = S.fold1M'

m118 :: Monad m => (a -> a -> m a) -> S.Vector a -> m ()
m118 = S.fold1M'_

m119 :: Monad m => (a -> a -> m a) -> S.Vector a -> m ()
m119 = S.fold1M_

m120 :: Monad m => (a -> b -> m a) -> a -> S.Vector b -> m a
m120 = S.foldM

m121 :: Monad m => (a -> b -> m a) -> a -> S.Vector b -> m a
m121 = S.foldM'

m122 :: Monad m => (a -> b -> m a) -> a -> S.Vector b -> m ()
m122 = S.foldM'_

m123 :: Monad m => (a -> b -> m a) -> a -> S.Vector b -> m ()
m123 = S.foldM_

m124 :: Monoid m => (a -> m) -> S.Vector a -> m
m124 = S.foldMap

m125 :: Monoid m => (a -> m) -> S.Vector a -> m
m125 = S.foldMap'

m126 :: (a -> b -> a) -> a -> S.Vector b -> a
m126 = S.foldl

m127 :: (a -> b -> a) -> a -> S.Vector b -> a
m127 = S.foldl'

m128 :: (a -> a -> a) -> S.Vector a -> a
m128 = S.foldl1

m129 :: (a -> a -> a) -> S.Vector a -> a
m129 = S.foldl1'

m130 :: (a -> b -> b) -> b -> S.Vector a -> b
m130 = S.foldr

m131 :: (a -> b -> b) -> b -> S.Vector a -> b
m131 = S.foldr'

m132 :: (a -> a -> a) -> S.Vector a -> a
m132 = S.foldr1

m133 :: (a -> a -> a) -> S.Vector a -> a
m133 = S.foldr1'

m134 :: Monad m => S.Vector a -> (a -> m b) -> m (S.Vector b)
m134 = S.forM

m135 :: Monad m => S.Vector a -> (a -> m b) -> m ()
m135 = S.forM_

m136 :: S.Vector a -> S.Vector a
m136 = S.force

m137 :: PrimMonad m => SM.MVector (PrimState m) a -> m (S.Vector a)
m137 = S.freeze

m138 :: V.Vector a -> S.Vector a
m138 = S.fromLazy

m139 :: [a] -> S.Vector a
m139 = S.fromList

m140 :: Int -> [a] -> S.Vector a
m140 = S.fromListN

m141 :: Int -> (Int -> a) -> S.Vector a
m141 = S.generate

m142 :: Monad m => Int -> (Int -> m a) -> m (S.Vector a)
m142 = S.generateM

m143 :: Eq a => S.Vector a -> [S.Vector a]
m143 = S.group

m144 :: (a -> a -> Bool) -> S.Vector a -> [S.Vector a]
m144 = S.groupBy

m145 :: S.Vector a -> a
m145 = S.head

m146 :: Monad m => S.Vector a -> m a
m146 = S.headM

m147 :: (Int -> a -> Bool) -> S.Vector a -> S.Vector a
m147 = S.ifilter

m148 :: Monad m => (a -> Int -> b -> m a) -> a -> S.Vector b -> m a
m148 = S.ifoldM

m149 :: Monad m => (a -> Int -> b -> m a) -> a -> S.Vector b -> m a
m149 = S.ifoldM'

m150 :: Monad m => (a -> Int -> b -> m a) -> a -> S.Vector b -> m ()
m150 = S.ifoldM'_

m151 :: Monad m => (a -> Int -> b -> m a) -> a -> S.Vector b -> m ()
m151 = S.ifoldM_

m152 :: (a -> Int -> b -> a) -> a -> S.Vector b -> a
m152 = S.ifoldl

m153 :: (a -> Int -> b -> a) -> a -> S.Vector b -> a
m153 = S.ifoldl'

m154 :: (Int -> a -> b -> b) -> b -> S.Vector a -> b
m154 = S.ifoldr

m155 :: (Int -> a -> b -> b) -> b -> S.Vector a -> b
m155 = S.ifoldr'

m156 :: Monad m => S.Vector a -> (Int -> a -> m b) -> m (S.Vector b)
m156 = S.iforM

m157 :: Monad m => S.Vector a -> (Int -> a -> m b) -> m ()
m157 = S.iforM_

m158 :: (Int -> a -> b) -> S.Vector a -> S.Vector b
m158 = S.imap

m159 :: Monad m => (Int -> a -> m b) -> S.Vector a -> m (S.Vector b)
m159 = S.imapM

m160 :: Monad m => (Int -> a -> m b) -> S.Vector a -> m ()
m160 = S.imapM_

m161 :: (Int -> a -> Maybe b) -> S.Vector a -> S.Vector b
m161 = S.imapMaybe

m162 :: Monad m => (Int -> a -> m (Maybe b)) -> S.Vector a -> m (S.Vector b)
m162 = S.imapMaybeM

m163 :: Monad m => S.Vector a -> Int -> m a
m163 = S.indexM

m164 :: S.Vector a -> S.Vector (Int, a)
m164 = S.indexed

m165 :: S.Vector a -> S.Vector a
m165 = S.init

m166 :: (Int -> a -> b -> a) -> a -> S.Vector b -> S.Vector a
m166 = S.iscanl

m167 :: (Int -> a -> b -> a) -> a -> S.Vector b -> S.Vector a
m167 = S.iscanl'

m168 :: (Int -> a -> b -> b) -> b -> S.Vector a -> S.Vector b
m168 = S.iscanr

m169 :: (Int -> a -> b -> b) -> b -> S.Vector a -> S.Vector b
m169 = S.iscanr'

m170 :: Int -> (a -> a) -> a -> S.Vector a
m170 = S.iterateN

m171 :: Monad m => Int -> (a -> m a) -> a -> m (S.Vector a)
m171 = S.iterateNM

m172 :: (Int -> a -> b -> c) -> S.Vector a -> S.Vector b -> S.Vector c
m172 = S.izipWith

m173 :: (Int -> a -> b -> c -> d) -> S.Vector a -> S.Vector b -> S.Vector c -> S.Vector d
m173 = S.izipWith3

m174 :: (Int -> a -> b -> c -> d -> e) -> S.Vector a -> S.Vector b -> S.Vector c -> S.Vector d -> S.Vector e
m174 = S.izipWith4

m175 :: (Int -> a -> b -> c -> d -> e -> f) -> S.Vector a -> S.Vector b -> S.Vector c -> S.Vector d -> S.Vector e -> S.Vector f
m175 = S.izipWith5

m176 :: (Int -> a -> b -> c -> d -> e -> f -> g) -> S.Vector a -> S.Vector b -> S.Vector c -> S.Vector d -> S.Vector e -> S.Vector f -> S.Vector g
m176 = S.izipWith6

m177 :: Monad m => (Int -> a -> b -> m c) -> S.Vector a -> S.Vector b -> m (S.Vector c)
m177 = S.izipWithM

m178 :: Monad m => (Int -> a -> b -> m c) -> S.Vector a -> S.Vector b -> m ()
m178 = S.izipWithM_

m179 :: S.Vector a -> a
m179 = S.last

m180 :: Monad m => S.Vector a -> m a
m180 = S.lastM

m181 :: S.Vector a -> Int
m181 = S.length

m182 :: (a -> b) -> S.Vector a -> S.Vector b
m182 = S.map

m183 :: Monad m => (a -> m b) -> S.Vector a -> m (S.Vector b)
m183 = S.mapM

m184 :: Monad m => (a -> m b) -> S.Vector a -> m ()
m184 = S.mapM_

m185 :: (a -> Maybe b) -> S.Vector a -> S.Vector b
m185 = S.mapMaybe

m186 :: Monad m => (a -> m (Maybe b)) -> S.Vector a -> m (S.Vector b)
m186 = S.mapMaybeM

m187 :: Ord a => S.Vector a -> Int
m187 = S.maxIndex

m188 :: (a -> a -> Ordering) -> S.Vector a -> Int
m188 = S.maxIndexBy

m189 :: Ord a => S.Vector a -> a
m189 = S.maximum

m190 :: (a -> a -> Ordering) -> S.Vector a -> a
m190 = S.maximumBy

m191 :: Ord b => (a -> b) -> S.Vector a -> a
m191 = S.maximumOn

m192 :: Ord a => S.Vector a -> Int
m192 = S.minIndex

m193 :: (a -> a -> Ordering) -> S.Vector a -> Int
m193 = S.minIndexBy

m194 :: Ord a => S.Vector a -> a
m194 = S.minimum

m195 :: (a -> a -> Ordering) -> S.Vector a -> a
m195 = S.minimumBy

m196 :: Ord b => (a -> b) -> S.Vector a -> a
m196 = S.minimumOn

m197 :: (forall s. SM.MVector s a -> ST s ()) -> S.Vector a -> S.Vector a
m197 = S.modify

m198 :: Eq a => a -> S.Vector a -> Bool
m198 = S.notElem

m199 :: S.Vector a -> Bool
m199 = S.null

m200 :: S.Vector Bool -> Bool
m200 = S.or

m201 :: (a -> Bool) -> S.Vector a -> (S.Vector a, S.Vector a)
m201 = S.partition

m202 :: (a -> Either b c) -> S.Vector a -> (S.Vector b, S.Vector c)
m202 = S.partitionWith

m203 :: (a -> b -> a) -> a -> S.Vector b -> S.Vector a
m203 = S.postscanl

m204 :: (a -> b -> a) -> a -> S.Vector b -> S.Vector a
m204 = S.postscanl'

m205 :: (a -> b -> b) -> b -> S.Vector a -> S.Vector b
m205 = S.postscanr

m206 :: (a -> b -> b) -> b -> S.Vector a -> S.Vector b
m206 = S.postscanr'

m207 :: (a -> b -> a) -> a -> S.Vector b -> S.Vector a
m207 = S.prescanl

m208 :: (a -> b -> a) -> a -> S.Vector b -> S.Vector a
m208 = S.prescanl'

m209 :: (a -> b -> b) -> b -> S.Vector a -> S.Vector b
m209 = S.prescanr

m210 :: (a -> b -> b) -> b -> S.Vector a -> S.Vector b
m210 = S.prescanr'

m211 :: Num a => S.Vector a -> a
m211 = S.product

m212 :: Int -> a -> S.Vector a
m212 = S.replicate

m213 :: Monad m => Int -> m a -> m (S.Vector a)
m213 = S.replicateM

m214 :: S.Vector a -> S.Vector a
m214 = S.reverse

m215 :: (a -> b -> a) -> a -> S.Vector b -> S.Vector a
m215 = S.scanl

m216 :: (a -> b -> a) -> a -> S.Vector b -> S.Vector a
m216 = S.scanl'

m217 :: (a -> a -> a) -> S.Vector a -> S.Vector a
m217 = S.scanl1

m218 :: (a -> a -> a) -> S.Vector a -> S.Vector a
m218 = S.scanl1'

m219 :: (a -> b -> b) -> b -> S.Vector a -> S.Vector b
m219 = S.scanr

m220 :: (a -> b -> b) -> b -> S.Vector a -> S.Vector b
m220 = S.scanr'

m221 :: (a -> a -> a) -> S.Vector a -> S.Vector a
m221 = S.scanr1

m222 :: (a -> a -> a) -> S.Vector a -> S.Vector a
m222 = S.scanr1'

m223 :: Monad m => S.Vector (m a) -> m (S.Vector a)
m223 = S.sequence

m224 :: Monad m => S.Vector (m a) -> m ()
m224 = S.sequence_

m225 :: a -> S.Vector a
m225 = S.singleton

m226 :: Int -> Int -> S.Vector a -> S.Vector a
m226 = S.slice

m227 :: S.Vector a -> a -> S.Vector a
m227 = S.snoc

m228 :: (a -> Bool) -> S.Vector a -> (S.Vector a, S.Vector a)
m228 = S.span

m229 :: (a -> Bool) -> S.Vector a -> (S.Vector a, S.Vector a)
m229 = S.spanR

m230 :: Int -> S.Vector a -> (S.Vector a, S.Vector a)
m230 = S.splitAt

m231 :: Num a => S.Vector a -> a
m231 = S.sum

m232 :: S.Vector a -> S.Vector a
m232 = S.tail

m233 :: Int -> S.Vector a -> S.Vector a
m233 = S.take

m234 :: (a -> Bool) -> S.Vector a -> S.Vector a
m234 = S.takeWhile

m235 :: PrimMonad m => S.Vector a -> m (SM.MVector (PrimState m) a)
m235 = S.thaw

m236 :: S.Vector a -> V.Vector a
m236 = S.toLazy

m237 :: S.Vector a -> [a]
m237 = S.toList

m238 :: S.Vector a -> Maybe (a, S.Vector a)
m238 = S.uncons

m239 :: (b -> Maybe (a, b)) -> b -> S.Vector a
m239 = S.unfoldr

m240 :: Int -> (b -> (a, b)) -> b -> S.Vector a
m240 = S.unfoldrExactN

m241 :: Monad m => Int -> (b -> m (a, b)) -> b -> m (S.Vector a)
m241 = S.unfoldrExactNM

m242 :: Monad m => (b -> m (Maybe (a, b))) -> b -> m (S.Vector a)
m242 = S.unfoldrM

m243 :: Int -> (b -> Maybe (a, b)) -> b -> S.Vector a
m243 = S.unfoldrN

m244 :: Monad m => Int -> (b -> m (Maybe (a, b))) -> b -> m (S.Vector a)
m244 = S.unfoldrNM

m245 :: Eq a => S.Vector a -> S.Vector a
m245 = S.uniq

m246 :: (a -> b -> a) -> S.Vector a -> [(Int, b)] -> S.Vector a
m246 = S.unsafeAccum

m247 :: (a -> b -> a) -> S.Vector a -> S.Vector (Int, b) -> S.Vector a
m247 = S.unsafeAccumulate

m248 :: (a -> b -> a) -> S.Vector a -> S.Vector Int -> S.Vector b -> S.Vector a
m248 = S.unsafeAccumulate_

m249 :: S.Vector a -> S.Vector Int -> S.Vector a
m249 = S.unsafeBackpermute

m250 :: PrimMonad m => SM.MVector (PrimState m) a -> S.Vector a -> m ()
m250 = S.unsafeCopy

m251 :: Int -> S.Vector a -> S.Vector a
m251 = S.unsafeDrop

m252 :: PrimMonad m => SM.MVector (PrimState m) a -> m (S.Vector a)
m252 = S.unsafeFreeze

m253 :: S.Vector a -> a
m253 = S.unsafeHead

m254 :: Monad m => S.Vector a -> m a
m254 = S.unsafeHeadM

m255 :: S.Vector a -> Int -> a
m255 = S.unsafeIndex

m256 :: Monad m => S.Vector a -> Int -> m a
m256 = S.unsafeIndexM

m257 :: S.Vector a -> S.Vector a
m257 = S.unsafeInit

m258 :: S.Vector a -> a
m258 = S.unsafeLast

m259 :: Monad m => S.Vector a -> m a
m259 = S.unsafeLastM

m260 :: Int -> Int -> S.Vector a -> S.Vector a
m260 = S.unsafeSlice

m261 :: S.Vector a -> S.Vector a
m261 = S.unsafeTail

m262 :: Int -> S.Vector a -> S.Vector a
m262 = S.unsafeTake

m263 :: PrimMonad m => S.Vector a -> m (SM.MVector (PrimState m) a)
m263 = S.unsafeThaw

m264 :: S.Vector a -> [(Int, a)] -> S.Vector a
m264 = S.unsafeUpd

m265 :: S.Vector a -> S.Vector (Int, a) -> S.Vector a
m265 = S.unsafeUpdate

m266 :: S.Vector a -> S.Vector Int -> S.Vector a -> S.Vector a
m266 = S.unsafeUpdate_

m267 :: S.Vector a -> Maybe (S.Vector a, a)
m267 = S.unsnoc

m268 :: (a -> Bool) -> S.Vector a -> (S.Vector a, S.Vector a)
m268 = S.unstablePartition

m269 :: S.Vector (a, b) -> (S.Vector a, S.Vector b)
m269 = S.unzip

m270 :: S.Vector (a, b, c) -> (S.Vector a, S.Vector b, S.Vector c)
m270 = S.unzip3

m271 :: S.Vector (a, b, c, d) -> (S.Vector a, S.Vector b, S.Vector c, S.Vector d)
m271 = S.unzip4

m272 :: S.Vector (a, b, c, d, e) -> (S.Vector a, S.Vector b, S.Vector c, S.Vector d, S.Vector e)
m272 = S.unzip5

m273 :: S.Vector (a, b, c, d, e, f) -> (S.Vector a, S.Vector b, S.Vector c, S.Vector d, S.Vector e, S.Vector f)
m273 = S.unzip6

m274 :: S.Vector a -> S.Vector (Int, a) -> S.Vector a
m274 = S.update

m275 :: S.Vector a -> S.Vector Int -> S.Vector a -> S.Vector a
m275 = S.update_

m276 :: S.Vector a -> S.Vector b -> S.Vector (a, b)
m276 = S.zip

m277 :: S.Vector a -> S.Vector b -> S.Vector c -> S.Vector (a, b, c)
m277 = S.zip3

m278 :: S.Vector a -> S.Vector b -> S.Vector c -> S.Vector d -> S.Vector (a, b, c, d)
m278 = S.zip4

m279 :: S.Vector a -> S.Vector b -> S.Vector c -> S.Vector d -> S.Vector e -> S.Vector (a, b, c, d, e)
m279 = S.zip5

m280 :: S.Vector a -> S.Vector b -> S.Vector c -> S.Vector d -> S.Vector e -> S.Vector f -> S.Vector (a, b, c, d, e, f)
m280 = S.zip6

m281 :: (a -> b -> c) -> S.Vector a -> S.Vector b -> S.Vector c
m281 = S.zipWith

m282 :: (a -> b -> c -> d) -> S.Vector a -> S.Vector b -> S.Vector c -> S.Vector d
m282 = S.zipWith3

m283 :: (a -> b -> c -> d -> e) -> S.Vector a -> S.Vector b -> S.Vector c -> S.Vector d -> S.Vector e
m283 = S.zipWith4

m284 :: (a -> b -> c -> d -> e -> f) -> S.Vector a -> S.Vector b -> S.Vector c -> S.Vector d -> S.Vector e -> S.Vector f
m284 = S.zipWith5

m285 :: (a -> b -> c -> d -> e -> f -> g) -> S.Vector a -> S.Vector b -> S.Vector c -> S.Vector d -> S.Vector e -> S.Vector f -> S.Vector g
m285 = S.zipWith6

m286 :: Monad m => (a -> b -> m c) -> S.Vector a -> S.Vector b -> m (S.Vector c)
m286 = S.zipWithM

m287 :: Monad m => (a -> b -> m c) -> S.Vector a -> S.Vector b -> m ()
m287 = S.zipWithM_

m288 :: PrimMonad m => SM.MVector (PrimState m) a -> m ()
m288 = SM.clear

m289 :: PrimMonad m => SM.MVector (PrimState m) a -> m (SM.MVector (PrimState m) a)
m289 = SM.clone

m290 :: PrimMonad m => SM.MVector (PrimState m) a -> SM.MVector (PrimState m) a -> m ()
m290 = SM.copy

m291 :: Int -> SM.MVector s a -> SM.MVector s a
m291 = SM.drop

m292 :: PrimMonad m => SM.MVector (PrimState m) a -> Int -> a -> m a
m292 = SM.exchange

m293 :: PrimMonad m => (b -> a -> m b) -> b -> SM.MVector (PrimState m) a -> m b
m293 = SM.foldM

m294 :: PrimMonad m => (b -> a -> m b) -> b -> SM.MVector (PrimState m) a -> m b
m294 = SM.foldM'

m295 :: PrimMonad m => (b -> a -> b) -> b -> SM.MVector (PrimState m) a -> m b
m295 = SM.foldl

m296 :: PrimMonad m => (b -> a -> b) -> b -> SM.MVector (PrimState m) a -> m b
m296 = SM.foldl'

m297 :: PrimMonad m => (a -> b -> b) -> b -> SM.MVector (PrimState m) a -> m b
m297 = SM.foldr

m298 :: PrimMonad m => (a -> b -> b) -> b -> SM.MVector (PrimState m) a -> m b
m298 = SM.foldr'

m299 :: PrimMonad m => (a -> b -> m b) -> b -> SM.MVector (PrimState m) a -> m b
m299 = SM.foldrM

m300 :: PrimMonad m => (a -> b -> m b) -> b -> SM.MVector (PrimState m) a -> m b
m300 = SM.foldrM'

m301 :: PrimMonad m => SM.MVector (PrimState m) a -> (a -> m b) -> m ()
m301 = SM.forM_

m302 :: PrimMonad m => VM.MVector (PrimState m) a -> m (SM.MVector (PrimState m) a)
m302 = SM.fromLazy

m303 :: PrimMonad m => Int -> (Int -> a) -> m (SM.MVector (PrimState m) a)
m303 = SM.generate

m304 :: PrimMonad m => Int -> (Int -> m a) -> m (SM.MVector (PrimState m) a)
m304 = SM.generateM

m305 :: PrimMonad m => SM.MVector (PrimState m) a -> Int -> m (SM.MVector (PrimState m) a)
m305 = SM.grow

m306 :: PrimMonad m => (b -> Int -> a -> m b) -> b -> SM.MVector (PrimState m) a -> m b
m306 = SM.ifoldM

m307 :: PrimMonad m => (b -> Int -> a -> m b) -> b -> SM.MVector (PrimState m) a -> m b
m307 = SM.ifoldM'

m308 :: PrimMonad m => (b -> Int -> a -> b) -> b -> SM.MVector (PrimState m) a -> m b
m308 = SM.ifoldl

m309 :: PrimMonad m => (b -> Int -> a -> b) -> b -> SM.MVector (PrimState m) a -> m b
m309 = SM.ifoldl'

m310 :: PrimMonad m => (Int -> a -> b -> b) -> b -> SM.MVector (PrimState m) a -> m b
m310 = SM.ifoldr

m311 :: PrimMonad m => (Int -> a -> b -> b) -> b -> SM.MVector (PrimState m) a -> m b
m311 = SM.ifoldr'

m312 :: PrimMonad m => (Int -> a -> b -> m b) -> b -> SM.MVector (PrimState m) a -> m b
m312 = SM.ifoldrM

m313 :: PrimMonad m => (Int -> a -> b -> m b) -> b -> SM.MVector (PrimState m) a -> m b
m313 = SM.ifoldrM'

m314 :: PrimMonad m => SM.MVector (PrimState m) a -> (Int -> a -> m b) -> m ()
m314 = SM.iforM_

m315 :: PrimMonad m => (Int -> a -> m b) -> SM.MVector (PrimState m) a -> m ()
m315 = SM.imapM_

m316 :: SM.MVector s a -> SM.MVector s a
m316 = SM.init

m317 :: SM.MVector s a -> Int
m317 = SM.length

m318 :: PrimMonad m => (a -> m b) -> SM.MVector (PrimState m) a -> m ()
m318 = SM.mapM_

m319 :: PrimMonad m => SM.MVector (PrimState m) a -> (a -> a) -> Int -> m ()
m319 = SM.modify

m320 :: PrimMonad m => SM.MVector (PrimState m) a -> (a -> m a) -> Int -> m ()
m320 = SM.modifyM

m321 :: PrimMonad m => SM.MVector (PrimState m) a -> SM.MVector (PrimState m) a -> m ()
m321 = SM.move

m322 :: PrimMonad m => Int -> m (SM.MVector (PrimState m) a)
m322 = SM.new

m323 :: (PrimMonad m, Ord e) => SM.MVector (PrimState m) e -> m Bool
m323 = SM.nextPermutation

m324 :: PrimMonad m => (e -> e -> Ordering) -> SM.MVector (PrimState m) e -> m Bool
m324 = SM.nextPermutationBy

m325 :: SM.MVector s a -> Bool
m325 = SM.null

m326 :: SM.MVector s a -> SM.MVector s a -> Bool
m326 = SM.overlaps

m327 :: (PrimMonad m, Ord e) => SM.MVector (PrimState m) e -> m Bool
m327 = SM.prevPermutation

m328 :: PrimMonad m => (e -> e -> Ordering) -> SM.MVector (PrimState m) e -> m Bool
m328 = SM.prevPermutationBy

m329 :: PrimMonad m => SM.MVector (PrimState m) a -> Int -> m a
m329 = SM.read

m330 :: PrimMonad m => SM.MVector (PrimState m) a -> Int -> m (Maybe a)
m330 = SM.readMaybe

m331 :: PrimMonad m => Int -> a -> m (SM.MVector (PrimState m) a)
m331 = SM.replicate

m332 :: PrimMonad m => Int -> m a -> m (SM.MVector (PrimState m) a)
m332 = SM.replicateM

m333 :: PrimMonad m => SM.MVector (PrimState m) a -> a -> m ()
m333 = SM.set

m334 :: Int -> Int -> SM.MVector s a -> SM.MVector s a
m334 = SM.slice

m335 :: Int -> SM.MVector s a -> (SM.MVector s a, SM.MVector s a)
m335 = SM.splitAt

m336 :: PrimMonad m => SM.MVector (PrimState m) a -> Int -> Int -> m ()
m336 = SM.swap

m337 :: SM.MVector s a -> SM.MVector s a
m337 = SM.tail

m338 :: Int -> SM.MVector s a -> SM.MVector s a
m338 = SM.take

m339 :: SM.MVector s a -> VM.MVector s a
m339 = SM.toLazy

m340 :: PrimMonad m => SM.MVector (PrimState m) a -> SM.MVector (PrimState m) a -> m ()
m340 = SM.unsafeCopy

m341 :: Int -> SM.MVector s a -> SM.MVector s a
m341 = SM.unsafeDrop

m342 :: PrimMonad m => SM.MVector (PrimState m) a -> Int -> a -> m a
m342 = SM.unsafeExchange

m343 :: PrimMonad m => SM.MVector (PrimState m) a -> Int -> m (SM.MVector (PrimState m) a)
m343 = SM.unsafeGrow

m344 :: SM.MVector s a -> SM.MVector s a
m344 = SM.unsafeInit

m345 :: PrimMonad m => SM.MVector (PrimState m) a -> (a -> a) -> Int -> m ()
m345 = SM.unsafeModify

m346 :: PrimMonad m => SM.MVector (PrimState m) a -> (a -> m a) -> Int -> m ()
m346 = SM.unsafeModifyM

m347 :: PrimMonad m => SM.MVector (PrimState m) a -> SM.MVector (PrimState m) a -> m ()
m347 = SM.unsafeMove

m348 :: PrimMonad m => Int -> m (SM.MVector (PrimState m) a)
m348 = SM.unsafeNew

m349 :: PrimMonad m => SM.MVector (PrimState m) a -> Int -> m a
m349 = SM.unsafeRead

m350 :: Int -> Int -> SM.MVector s a -> SM.MVector s a
m350 = SM.unsafeSlice

m351 :: PrimMonad m => SM.MVector (PrimState m) a -> Int -> Int -> m ()
m351 = SM.unsafeSwap

m352 :: SM.MVector s a -> SM.MVector s a
m352 = SM.unsafeTail

m353 :: Int -> SM.MVector s a -> SM.MVector s a
m353 = SM.unsafeTake

m354 :: PrimMonad m => SM.MVector (PrimState m) a -> Int -> a -> m ()
m354 = SM.unsafeWrite

m355 :: PrimMonad m => SM.MVector (PrimState m) a -> Int -> a -> m ()
m355 = SM.write

m356 :: U.Unbox a => U.Vector a -> Int -> a
m356 = (U.!)

m357 :: U.Unbox a => U.Vector a -> Int -> Maybe a
m357 = (U.!?)

m358 :: U.Unbox a => U.Vector a -> U.Vector a -> U.Vector a
m358 = (U.++)

m359 :: U.Unbox a => U.Vector a -> [(Int, a)] -> U.Vector a
m359 = (U.//)

m360 :: U.Unbox a => (a -> b -> a) -> U.Vector a -> [(Int, b)] -> U.Vector a
m360 = U.accum

m361 :: (U.Unbox a, U.Unbox b) => (a -> b -> a) -> U.Vector a -> U.Vector (Int, b) -> U.Vector a
m361 = U.accumulate

m362 :: (U.Unbox a, U.Unbox b) => (a -> b -> a) -> U.Vector a -> U.Vector Int -> U.Vector b -> U.Vector a
m362 = U.accumulate_

m363 :: U.Unbox a => (a -> Bool) -> U.Vector a -> Bool
m363 = U.all

m364 :: U.Vector Bool -> Bool
m364 = U.and

m365 :: U.Unbox a => (a -> Bool) -> U.Vector a -> Bool
m365 = U.any

m366 :: U.Unbox a => U.Vector a -> U.Vector Int -> U.Vector a
m366 = U.backpermute

m367 :: U.Unbox a => (a -> Bool) -> U.Vector a -> (U.Vector a, U.Vector a)
m367 = U.break

m368 :: U.Unbox a => (a -> Bool) -> U.Vector a -> (U.Vector a, U.Vector a)
m368 = U.breakR

m369 :: (U.Unbox a, U.Unbox b) => (a -> b -> Ordering) -> U.Vector a -> U.Vector b -> Ordering
m369 = U.cmpBy

m370 :: U.Unbox a => [U.Vector a] -> U.Vector a
m370 = U.concat

m371 :: (U.Unbox a, U.Unbox b) => (a -> U.Vector b) -> U.Vector a -> U.Vector b
m371 = U.concatMap

m372 :: U.Unbox a => a -> U.Vector a -> U.Vector a
m372 = U.cons

m373 :: U.Unbox a => Int -> (U.Vector a -> a) -> U.Vector a
m373 = U.constructN

m374 :: U.Unbox a => Int -> (U.Vector a -> a) -> U.Vector a
m374 = U.constructrN

m375 :: (U.Unbox a, PrimMonad m) => U.MVector (PrimState m) a -> U.Vector a -> m ()
m375 = U.copy

m376 :: U.Unbox a => (forall s. ST s (U.MVector s a)) -> U.Vector a
m376 = U.create

m377 :: (Traversable f, U.Unbox a) => (forall s. ST s (f (U.MVector s a))) -> f (U.Vector a)
m377 = U.createT

m378 :: U.Unbox a => Int -> U.Vector a -> U.Vector a
m378 = U.drop

m379 :: U.Unbox a => (a -> Bool) -> U.Vector a -> U.Vector a
m379 = U.dropWhile

m380 :: (U.Unbox a, Eq a) => a -> U.Vector a -> Bool
m380 = U.elem

m381 :: (U.Unbox a, Eq a) => a -> U.Vector a -> Maybe Int
m381 = U.elemIndex

m382 :: (U.Unbox a, Eq a) => a -> U.Vector a -> U.Vector Int
m382 = U.elemIndices

m383 :: U.Unbox a => U.Vector a
m383 = U.empty

m384 :: (U.Unbox a, Num a) => a -> Int -> U.Vector a
m384 = U.enumFromN

m385 :: (U.Unbox a, Num a) => a -> a -> Int -> U.Vector a
m385 = U.enumFromStepN

m386 :: (U.Unbox a, Enum a) => a -> a -> a -> U.Vector a
m386 = U.enumFromThenTo

m387 :: (U.Unbox a, Enum a) => a -> a -> U.Vector a
m387 = U.enumFromTo

m388 :: (U.Unbox a, U.Unbox b) => (a -> b -> Bool) -> U.Vector a -> U.Vector b -> Bool
m388 = U.eqBy

m389 :: U.Unbox a => (a -> Bool) -> U.Vector a -> U.Vector a
m389 = U.filter

m390 :: (Monad m, U.Unbox a) => (a -> m Bool) -> U.Vector a -> m (U.Vector a)
m390 = U.filterM

m391 :: U.Unbox a => (a -> Bool) -> U.Vector a -> Maybe a
m391 = U.find

m392 :: U.Unbox a => (a -> Bool) -> U.Vector a -> Maybe Int
m392 = U.findIndex

m393 :: U.Unbox a => (a -> Bool) -> U.Vector a -> Maybe Int
m393 = U.findIndexR

m394 :: U.Unbox a => (a -> Bool) -> U.Vector a -> U.Vector Int
m394 = U.findIndices

m395 :: (Monad m, U.Unbox a) => (a -> a -> m a) -> U.Vector a -> m a
m395 = U.fold1M

m396 :: (Monad m, U.Unbox a) => (a -> a -> m a) -> U.Vector a -> m a
m396 = U.fold1M'

m397 :: (Monad m, U.Unbox a) => (a -> a -> m a) -> U.Vector a -> m ()
m397 = U.fold1M'_

m398 :: (Monad m, U.Unbox a) => (a -> a -> m a) -> U.Vector a -> m ()
m398 = U.fold1M_

m399 :: (Monad m, U.Unbox b) => (a -> b -> m a) -> a -> U.Vector b -> m a
m399 = U.foldM

m400 :: (Monad m, U.Unbox b) => (a -> b -> m a) -> a -> U.Vector b -> m a
m400 = U.foldM'

m401 :: (Monad m, U.Unbox b) => (a -> b -> m a) -> a -> U.Vector b -> m ()
m401 = U.foldM'_

m402 :: (Monad m, U.Unbox b) => (a -> b -> m a) -> a -> U.Vector b -> m ()
m402 = U.foldM_

m403 :: (Monoid m, U.Unbox a) => (a -> m) -> U.Vector a -> m
m403 = U.foldMap

m404 :: (Monoid m, U.Unbox a) => (a -> m) -> U.Vector a -> m
m404 = U.foldMap'

m405 :: U.Unbox b => (a -> b -> a) -> a -> U.Vector b -> a
m405 = U.foldl

m406 :: U.Unbox b => (a -> b -> a) -> a -> U.Vector b -> a
m406 = U.foldl'

m407 :: U.Unbox a => (a -> a -> a) -> U.Vector a -> a
m407 = U.foldl1

m408 :: U.Unbox a => (a -> a -> a) -> U.Vector a -> a
m408 = U.foldl1'

m409 :: U.Unbox a => (a -> b -> b) -> b -> U.Vector a -> b
m409 = U.foldr

m410 :: U.Unbox a => (a -> b -> b) -> b -> U.Vector a -> b
m410 = U.foldr'

m411 :: U.Unbox a => (a -> a -> a) -> U.Vector a -> a
m411 = U.foldr1

m412 :: U.Unbox a => (a -> a -> a) -> U.Vector a -> a
m412 = U.foldr1'

m413 :: (Monad m, U.Unbox a, U.Unbox b) => U.Vector a -> (a -> m b) -> m (U.Vector b)
m413 = U.forM

m414 :: (Monad m, U.Unbox a) => U.Vector a -> (a -> m b) -> m ()
m414 = U.forM_

m415 :: U.Unbox a => U.Vector a -> U.Vector a
m415 = U.force

m416 :: (U.Unbox a, PrimMonad m) => U.MVector (PrimState m) a -> m (U.Vector a)
m416 = U.freeze

m417 :: U.Unbox a => [a] -> U.Vector a
m417 = U.fromList

m418 :: U.Unbox a => Int -> [a] -> U.Vector a
m418 = U.fromListN

m419 :: U.Unbox a => Int -> (Int -> a) -> U.Vector a
m419 = U.generate

m420 :: (Monad m, U.Unbox a) => Int -> (Int -> m a) -> m (U.Vector a)
m420 = U.generateM

m421 :: (U.Unbox a, Eq a) => U.Vector a -> [U.Vector a]
m421 = U.group

m422 :: U.Unbox a => (a -> a -> Bool) -> U.Vector a -> [U.Vector a]
m422 = U.groupBy

m423 :: U.Unbox a => U.Vector a -> a
m423 = U.head

m424 :: (U.Unbox a, Monad m) => U.Vector a -> m a
m424 = U.headM

m425 :: U.Unbox a => (Int -> a -> Bool) -> U.Vector a -> U.Vector a
m425 = U.ifilter

m426 :: (Monad m, U.Unbox b) => (a -> Int -> b -> m a) -> a -> U.Vector b -> m a
m426 = U.ifoldM

m427 :: (Monad m, U.Unbox b) => (a -> Int -> b -> m a) -> a -> U.Vector b -> m a
m427 = U.ifoldM'

m428 :: (Monad m, U.Unbox b) => (a -> Int -> b -> m a) -> a -> U.Vector b -> m ()
m428 = U.ifoldM'_

m429 :: (Monad m, U.Unbox b) => (a -> Int -> b -> m a) -> a -> U.Vector b -> m ()
m429 = U.ifoldM_

m430 :: U.Unbox b => (a -> Int -> b -> a) -> a -> U.Vector b -> a
m430 = U.ifoldl

m431 :: U.Unbox b => (a -> Int -> b -> a) -> a -> U.Vector b -> a
m431 = U.ifoldl'

m432 :: U.Unbox a => (Int -> a -> b -> b) -> b -> U.Vector a -> b
m432 = U.ifoldr

m433 :: U.Unbox a => (Int -> a -> b -> b) -> b -> U.Vector a -> b
m433 = U.ifoldr'

m434 :: (Monad m, U.Unbox a, U.Unbox b) => U.Vector a -> (Int -> a -> m b) -> m (U.Vector b)
m434 = U.iforM

m435 :: (Monad m, U.Unbox a) => U.Vector a -> (Int -> a -> m b) -> m ()
m435 = U.iforM_

m436 :: (U.Unbox a, U.Unbox b) => (Int -> a -> b) -> U.Vector a -> U.Vector b
m436 = U.imap

m437 :: (Monad m, U.Unbox a, U.Unbox b) => (Int -> a -> m b) -> U.Vector a -> m (U.Vector b)
m437 = U.imapM

m438 :: (Monad m, U.Unbox a) => (Int -> a -> m b) -> U.Vector a -> m ()
m438 = U.imapM_

m439 :: (U.Unbox a, U.Unbox b) => (Int -> a -> Maybe b) -> U.Vector a -> U.Vector b
m439 = U.imapMaybe

m440 :: (Monad m, U.Unbox a, U.Unbox b) => (Int -> a -> m (Maybe b)) -> U.Vector a -> m (U.Vector b)
m440 = U.imapMaybeM

m441 :: (U.Unbox a, Monad m) => U.Vector a -> Int -> m a
m441 = U.indexM

m442 :: U.Unbox a => U.Vector a -> U.Vector (Int, a)
m442 = U.indexed

m443 :: U.Unbox a => U.Vector a -> U.Vector a
m443 = U.init

m444 :: (U.Unbox a, U.Unbox b) => (Int -> a -> b -> a) -> a -> U.Vector b -> U.Vector a
m444 = U.iscanl

m445 :: (U.Unbox a, U.Unbox b) => (Int -> a -> b -> a) -> a -> U.Vector b -> U.Vector a
m445 = U.iscanl'

m446 :: (U.Unbox a, U.Unbox b) => (Int -> a -> b -> b) -> b -> U.Vector a -> U.Vector b
m446 = U.iscanr

m447 :: (U.Unbox a, U.Unbox b) => (Int -> a -> b -> b) -> b -> U.Vector a -> U.Vector b
m447 = U.iscanr'

m448 :: U.Unbox a => Int -> (a -> a) -> a -> U.Vector a
m448 = U.iterateN

m449 :: (Monad m, U.Unbox a) => Int -> (a -> m a) -> a -> m (U.Vector a)
m449 = U.iterateNM

m450 :: (U.Unbox a, U.Unbox b, U.Unbox c) => (Int -> a -> b -> c) -> U.Vector a -> U.Vector b -> U.Vector c
m450 = U.izipWith

m451 :: (U.Unbox a, U.Unbox b, U.Unbox c, U.Unbox d) => (Int -> a -> b -> c -> d) -> U.Vector a -> U.Vector b -> U.Vector c -> U.Vector d
m451 = U.izipWith3

m452 :: (U.Unbox a, U.Unbox b, U.Unbox c, U.Unbox d, U.Unbox e) => (Int -> a -> b -> c -> d -> e) -> U.Vector a -> U.Vector b -> U.Vector c -> U.Vector d -> U.Vector e
m452 = U.izipWith4

m453 :: (U.Unbox a, U.Unbox b, U.Unbox c, U.Unbox d, U.Unbox e, U.Unbox f) => (Int -> a -> b -> c -> d -> e -> f) -> U.Vector a -> U.Vector b -> U.Vector c -> U.Vector d -> U.Vector e -> U.Vector f
m453 = U.izipWith5

m454 :: (U.Unbox a, U.Unbox b, U.Unbox c, U.Unbox d, U.Unbox e, U.Unbox f, U.Unbox g) => (Int -> a -> b -> c -> d -> e -> f -> g) -> U.Vector a -> U.Vector b -> U.Vector c -> U.Vector d -> U.Vector e -> U.Vector f -> U.Vector g
m454 = U.izipWith6

m455 :: (Monad m, U.Unbox a, U.Unbox b, U.Unbox c) => (Int -> a -> b -> m c) -> U.Vector a -> U.Vector b -> m (U.Vector c)
m455 = U.izipWithM

m456 :: (Monad m, U.Unbox a, U.Unbox b) => (Int -> a -> b -> m c) -> U.Vector a -> U.Vector b -> m ()
m456 = U.izipWithM_

m457 :: U.Unbox a => U.Vector a -> a
m457 = U.last

m458 :: (U.Unbox a, Monad m) => U.Vector a -> m a
m458 = U.lastM

m459 :: U.Unbox a => U.Vector a -> Int
m459 = U.length

m460 :: (U.Unbox a, U.Unbox b) => (a -> b) -> U.Vector a -> U.Vector b
m460 = U.map

m461 :: (Monad m, U.Unbox a, U.Unbox b) => (a -> m b) -> U.Vector a -> m (U.Vector b)
m461 = U.mapM

m462 :: (Monad m, U.Unbox a) => (a -> m b) -> U.Vector a -> m ()
m462 = U.mapM_

m463 :: (U.Unbox a, U.Unbox b) => (a -> Maybe b) -> U.Vector a -> U.Vector b
m463 = U.mapMaybe

m464 :: (Monad m, U.Unbox a, U.Unbox b) => (a -> m (Maybe b)) -> U.Vector a -> m (U.Vector b)
m464 = U.mapMaybeM

m465 :: (U.Unbox a, Ord a) => U.Vector a -> Int
m465 = U.maxIndex

m466 :: U.Unbox a => (a -> a -> Ordering) -> U.Vector a -> Int
m466 = U.maxIndexBy

m467 :: (U.Unbox a, Ord a) => U.Vector a -> a
m467 = U.maximum

m468 :: U.Unbox a => (a -> a -> Ordering) -> U.Vector a -> a
m468 = U.maximumBy

m469 :: (Ord b, U.Unbox a) => (a -> b) -> U.Vector a -> a
m469 = U.maximumOn

m470 :: (U.Unbox a, Ord a) => U.Vector a -> Int
m470 = U.minIndex

m471 :: U.Unbox a => (a -> a -> Ordering) -> U.Vector a -> Int
m471 = U.minIndexBy

m472 :: (U.Unbox a, Ord a) => U.Vector a -> a
m472 = U.minimum

m473 :: U.Unbox a => (a -> a -> Ordering) -> U.Vector a -> a
m473 = U.minimumBy

m474 :: (Ord b, U.Unbox a) => (a -> b) -> U.Vector a -> a
m474 = U.minimumOn

m475 :: U.Unbox a => (forall s. U.MVector s a -> ST s ()) -> U.Vector a -> U.Vector a
m475 = U.modify

m476 :: (U.Unbox a, Eq a) => a -> U.Vector a -> Bool
m476 = U.notElem

m477 :: U.Unbox a => U.Vector a -> Bool
m477 = U.null

m478 :: U.Vector Bool -> Bool
m478 = U.or

m479 :: U.Unbox a => (a -> Bool) -> U.Vector a -> (U.Vector a, U.Vector a)
m479 = U.partition

m480 :: (U.Unbox a, U.Unbox b, U.Unbox c) => (a -> Either b c) -> U.Vector a -> (U.Vector b, U.Vector c)
m480 = U.partitionWith

m481 :: (U.Unbox a, U.Unbox b) => (a -> b -> a) -> a -> U.Vector b -> U.Vector a
m481 = U.postscanl

m482 :: (U.Unbox a, U.Unbox b) => (a -> b -> a) -> a -> U.Vector b -> U.Vector a
m482 = U.postscanl'

m483 :: (U.Unbox a, U.Unbox b) => (a -> b -> b) -> b -> U.Vector a -> U.Vector b
m483 = U.postscanr

m484 :: (U.Unbox a, U.Unbox b) => (a -> b -> b) -> b -> U.Vector a -> U.Vector b
m484 = U.postscanr'

m485 :: (U.Unbox a, U.Unbox b) => (a -> b -> a) -> a -> U.Vector b -> U.Vector a
m485 = U.prescanl

m486 :: (U.Unbox a, U.Unbox b) => (a -> b -> a) -> a -> U.Vector b -> U.Vector a
m486 = U.prescanl'

m487 :: (U.Unbox a, U.Unbox b) => (a -> b -> b) -> b -> U.Vector a -> U.Vector b
m487 = U.prescanr

m488 :: (U.Unbox a, U.Unbox b) => (a -> b -> b) -> b -> U.Vector a -> U.Vector b
m488 = U.prescanr'

m489 :: (U.Unbox a, Num a) => U.Vector a -> a
m489 = U.product

m490 :: U.Unbox a => Int -> a -> U.Vector a
m490 = U.replicate

m491 :: (Monad m, U.Unbox a) => Int -> m a -> m (U.Vector a)
m491 = U.replicateM

m492 :: U.Unbox a => U.Vector a -> U.Vector a
m492 = U.reverse

m493 :: (U.Unbox a, U.Unbox b) => (a -> b -> a) -> a -> U.Vector b -> U.Vector a
m493 = U.scanl

m494 :: (U.Unbox a, U.Unbox b) => (a -> b -> a) -> a -> U.Vector b -> U.Vector a
m494 = U.scanl'

m495 :: U.Unbox a => (a -> a -> a) -> U.Vector a -> U.Vector a
m495 = U.scanl1

m496 :: U.Unbox a => (a -> a -> a) -> U.Vector a -> U.Vector a
m496 = U.scanl1'

m497 :: (U.Unbox a, U.Unbox b) => (a -> b -> b) -> b -> U.Vector a -> U.Vector b
m497 = U.scanr

m498 :: (U.Unbox a, U.Unbox b) => (a -> b -> b) -> b -> U.Vector a -> U.Vector b
m498 = U.scanr'

m499 :: U.Unbox a => (a -> a -> a) -> U.Vector a -> U.Vector a
m499 = U.scanr1

m500 :: U.Unbox a => (a -> a -> a) -> U.Vector a -> U.Vector a
m500 = U.scanr1'

m501 :: U.Unbox a => a -> U.Vector a
m501 = U.singleton

m502 :: U.Unbox a => Int -> Int -> U.Vector a -> U.Vector a
m502 = U.slice

m503 :: U.Unbox a => U.Vector a -> a -> U.Vector a
m503 = U.snoc

m504 :: U.Unbox a => (a -> Bool) -> U.Vector a -> (U.Vector a, U.Vector a)
m504 = U.span

m505 :: U.Unbox a => (a -> Bool) -> U.Vector a -> (U.Vector a, U.Vector a)
m505 = U.spanR

m506 :: U.Unbox a => Int -> U.Vector a -> (U.Vector a, U.Vector a)
m506 = U.splitAt

m507 :: (U.Unbox a, Num a) => U.Vector a -> a
m507 = U.sum

m508 :: U.Unbox a => U.Vector a -> U.Vector a
m508 = U.tail

m509 :: U.Unbox a => Int -> U.Vector a -> U.Vector a
m509 = U.take

m510 :: U.Unbox a => (a -> Bool) -> U.Vector a -> U.Vector a
m510 = U.takeWhile

m511 :: (U.Unbox a, PrimMonad m) => U.Vector a -> m (U.MVector (PrimState m) a)
m511 = U.thaw

m512 :: U.Unbox a => U.Vector a -> [a]
m512 = U.toList

m513 :: U.Unbox a => U.Vector a -> Maybe (a, U.Vector a)
m513 = U.uncons

m514 :: U.Unbox a => (b -> Maybe (a, b)) -> b -> U.Vector a
m514 = U.unfoldr

m515 :: U.Unbox a => Int -> (b -> (a, b)) -> b -> U.Vector a
m515 = U.unfoldrExactN

m516 :: (Monad m, U.Unbox a) => Int -> (b -> m (a, b)) -> b -> m (U.Vector a)
m516 = U.unfoldrExactNM

m517 :: (Monad m, U.Unbox a) => (b -> m (Maybe (a, b))) -> b -> m (U.Vector a)
m517 = U.unfoldrM

m518 :: U.Unbox a => Int -> (b -> Maybe (a, b)) -> b -> U.Vector a
m518 = U.unfoldrN

m519 :: (Monad m, U.Unbox a) => Int -> (b -> m (Maybe (a, b))) -> b -> m (U.Vector a)
m519 = U.unfoldrNM

m520 :: (U.Unbox a, Eq a) => U.Vector a -> U.Vector a
m520 = U.uniq

m521 :: U.Unbox a => (a -> b -> a) -> U.Vector a -> [(Int, b)] -> U.Vector a
m521 = U.unsafeAccum

m522 :: (U.Unbox a, U.Unbox b) => (a -> b -> a) -> U.Vector a -> U.Vector (Int, b) -> U.Vector a
m522 = U.unsafeAccumulate

m523 :: (U.Unbox a, U.Unbox b) => (a -> b -> a) -> U.Vector a -> U.Vector Int -> U.Vector b -> U.Vector a
m523 = U.unsafeAccumulate_

m524 :: U.Unbox a => U.Vector a -> U.Vector Int -> U.Vector a
m524 = U.unsafeBackpermute

m525 :: (U.Unbox a, PrimMonad m) => U.MVector (PrimState m) a -> U.Vector a -> m ()
m525 = U.unsafeCopy

m526 :: U.Unbox a => Int -> U.Vector a -> U.Vector a
m526 = U.unsafeDrop

m527 :: (U.Unbox a, PrimMonad m) => U.MVector (PrimState m) a -> m (U.Vector a)
m527 = U.unsafeFreeze

m528 :: U.Unbox a => U.Vector a -> a
m528 = U.unsafeHead

m529 :: (U.Unbox a, Monad m) => U.Vector a -> m a
m529 = U.unsafeHeadM

m530 :: U.Unbox a => U.Vector a -> Int -> a
m530 = U.unsafeIndex

m531 :: (U.Unbox a, Monad m) => U.Vector a -> Int -> m a
m531 = U.unsafeIndexM

m532 :: U.Unbox a => U.Vector a -> U.Vector a
m532 = U.unsafeInit

m533 :: U.Unbox a => U.Vector a -> a
m533 = U.unsafeLast

m534 :: (U.Unbox a, Monad m) => U.Vector a -> m a
m534 = U.unsafeLastM

m535 :: U.Unbox a => Int -> Int -> U.Vector a -> U.Vector a
m535 = U.unsafeSlice

m536 :: U.Unbox a => U.Vector a -> U.Vector a
m536 = U.unsafeTail

m537 :: U.Unbox a => Int -> U.Vector a -> U.Vector a
m537 = U.unsafeTake

m538 :: (U.Unbox a, PrimMonad m) => U.Vector a -> m (U.MVector (PrimState m) a)
m538 = U.unsafeThaw

m539 :: U.Unbox a => U.Vector a -> [(Int, a)] -> U.Vector a
m539 = U.unsafeUpd

m540 :: U.Unbox a => U.Vector a -> U.Vector (Int, a) -> U.Vector a
m540 = U.unsafeUpdate

m541 :: U.Unbox a => U.Vector a -> U.Vector Int -> U.Vector a -> U.Vector a
m541 = U.unsafeUpdate_

m542 :: U.Unbox a => U.Vector a -> Maybe (U.Vector a, a)
m542 = U.unsnoc

m543 :: U.Unbox a => (a -> Bool) -> U.Vector a -> (U.Vector a, U.Vector a)
m543 = U.unstablePartition

m544 :: (U.Unbox a, U.Unbox b) => U.Vector (a, b) -> (U.Vector a, U.Vector b)
m544 = U.unzip

m545 :: (U.Unbox a, U.Unbox b, U.Unbox c) => U.Vector (a, b, c) -> (U.Vector a, U.Vector b, U.Vector c)
m545 = U.unzip3

m546 :: (U.Unbox a, U.Unbox b, U.Unbox c, U.Unbox d) => U.Vector (a, b, c, d) -> (U.Vector a, U.Vector b, U.Vector c, U.Vector d)
m546 = U.unzip4

m547 :: (U.Unbox a, U.Unbox b, U.Unbox c, U.Unbox d, U.Unbox e) => U.Vector (a, b, c, d, e) -> (U.Vector a, U.Vector b, U.Vector c, U.Vector d, U.Vector e)
m547 = U.unzip5

m548 :: (U.Unbox a, U.Unbox b, U.Unbox c, U.Unbox d, U.Unbox e, U.Unbox f) => U.Vector (a, b, c, d, e, f) -> (U.Vector a, U.Vector b, U.Vector c, U.Vector d, U.Vector e, U.Vector f)
m548 = U.unzip6

m549 :: U.Unbox a => U.Vector a -> U.Vector (Int, a) -> U.Vector a
m549 = U.update

m550 :: U.Unbox a => U.Vector a -> U.Vector Int -> U.Vector a -> U.Vector a
m550 = U.update_

m551 :: (U.Unbox a, U.Unbox b) => U.Vector a -> U.Vector b -> U.Vector (a, b)
m551 = U.zip

m552 :: (U.Unbox a, U.Unbox b, U.Unbox c) => U.Vector a -> U.Vector b -> U.Vector c -> U.Vector (a, b, c)
m552 = U.zip3

m553 :: (U.Unbox a, U.Unbox b, U.Unbox c, U.Unbox d) => U.Vector a -> U.Vector b -> U.Vector c -> U.Vector d -> U.Vector (a, b, c, d)
m553 = U.zip4

m554 :: (U.Unbox a, U.Unbox b, U.Unbox c, U.Unbox d, U.Unbox e) => U.Vector a -> U.Vector b -> U.Vector c -> U.Vector d -> U.Vector e -> U.Vector (a, b, c, d, e)
m554 = U.zip5

m555 :: (U.Unbox a, U.Unbox b, U.Unbox c, U.Unbox d, U.Unbox e, U.Unbox f) => U.Vector a -> U.Vector b -> U.Vector c -> U.Vector d -> U.Vector e -> U.Vector f -> U.Vector (a, b, c, d, e, f)
m555 = U.zip6

m556 :: (U.Unbox a, U.Unbox b, U.Unbox c) => (a -> b -> c) -> U.Vector a -> U.Vector b -> U.Vector c
m556 = U.zipWith

m557 :: (U.Unbox a, U.Unbox b, U.Unbox c, U.Unbox d) => (a -> b -> c -> d) -> U.Vector a -> U.Vector b -> U.Vector c -> U.Vector d
m557 = U.zipWith3

m558 :: (U.Unbox a, U.Unbox b, U.Unbox c, U.Unbox d, U.Unbox e) => (a -> b -> c -> d -> e) -> U.Vector a -> U.Vector b -> U.Vector c -> U.Vector d -> U.Vector e
m558 = U.zipWith4

m559 :: (U.Unbox a, U.Unbox b, U.Unbox c, U.Unbox d, U.Unbox e, U.Unbox f) => (a -> b -> c -> d -> e -> f) -> U.Vector a -> U.Vector b -> U.Vector c -> U.Vector d -> U.Vector e -> U.Vector f
m559 = U.zipWith5

m560 :: (U.Unbox a, U.Unbox b, U.Unbox c, U.Unbox d, U.Unbox e, U.Unbox f, U.Unbox g) => (a -> b -> c -> d -> e -> f -> g) -> U.Vector a -> U.Vector b -> U.Vector c -> U.Vector d -> U.Vector e -> U.Vector f -> U.Vector g
m560 = U.zipWith6

m561 :: (Monad m, U.Unbox a, U.Unbox b, U.Unbox c) => (a -> b -> m c) -> U.Vector a -> U.Vector b -> m (U.Vector c)
m561 = U.zipWithM

m562 :: (Monad m, U.Unbox a, U.Unbox b) => (a -> b -> m c) -> U.Vector a -> U.Vector b -> m ()
m562 = U.zipWithM_

m563 :: (PrimMonad m, U.Unbox a) => U.MVector (PrimState m) a -> m ()
m563 = UM.clear

m564 :: (PrimMonad m, U.Unbox a) => U.MVector (PrimState m) a -> m (U.MVector (PrimState m) a)
m564 = UM.clone

m565 :: (PrimMonad m, U.Unbox a) => U.MVector (PrimState m) a -> U.MVector (PrimState m) a -> m ()
m565 = UM.copy

m566 :: U.Unbox a => Int -> U.MVector s a -> U.MVector s a
m566 = UM.drop

m567 :: (PrimMonad m, U.Unbox a) => U.MVector (PrimState m) a -> Int -> a -> m a
m567 = UM.exchange

m568 :: (PrimMonad m, U.Unbox a) => (b -> a -> m b) -> b -> U.MVector (PrimState m) a -> m b
m568 = UM.foldM

m569 :: (PrimMonad m, U.Unbox a) => (b -> a -> m b) -> b -> U.MVector (PrimState m) a -> m b
m569 = UM.foldM'

m570 :: (PrimMonad m, U.Unbox a) => (b -> a -> b) -> b -> U.MVector (PrimState m) a -> m b
m570 = UM.foldl

m571 :: (PrimMonad m, U.Unbox a) => (b -> a -> b) -> b -> U.MVector (PrimState m) a -> m b
m571 = UM.foldl'

m572 :: (PrimMonad m, U.Unbox a) => (a -> b -> b) -> b -> U.MVector (PrimState m) a -> m b
m572 = UM.foldr

m573 :: (PrimMonad m, U.Unbox a) => (a -> b -> b) -> b -> U.MVector (PrimState m) a -> m b
m573 = UM.foldr'

m574 :: (PrimMonad m, U.Unbox a) => (a -> b -> m b) -> b -> U.MVector (PrimState m) a -> m b
m574 = UM.foldrM

m575 :: (PrimMonad m, U.Unbox a) => (a -> b -> m b) -> b -> U.MVector (PrimState m) a -> m b
m575 = UM.foldrM'

m576 :: (PrimMonad m, U.Unbox a) => U.MVector (PrimState m) a -> (a -> m b) -> m ()
m576 = UM.forM_

m577 :: (PrimMonad m, U.Unbox a) => Int -> (Int -> a) -> m (U.MVector (PrimState m) a)
m577 = UM.generate

m578 :: (PrimMonad m, U.Unbox a) => Int -> (Int -> m a) -> m (U.MVector (PrimState m) a)
m578 = UM.generateM

m579 :: (PrimMonad m, U.Unbox a) => U.MVector (PrimState m) a -> Int -> m (U.MVector (PrimState m) a)
m579 = UM.grow

m580 :: (PrimMonad m, U.Unbox a) => (b -> Int -> a -> m b) -> b -> U.MVector (PrimState m) a -> m b
m580 = UM.ifoldM

m581 :: (PrimMonad m, U.Unbox a) => (b -> Int -> a -> m b) -> b -> U.MVector (PrimState m) a -> m b
m581 = UM.ifoldM'

m582 :: (PrimMonad m, U.Unbox a) => (b -> Int -> a -> b) -> b -> U.MVector (PrimState m) a -> m b
m582 = UM.ifoldl

m583 :: (PrimMonad m, U.Unbox a) => (b -> Int -> a -> b) -> b -> U.MVector (PrimState m) a -> m b
m583 = UM.ifoldl'

m584 :: (PrimMonad m, U.Unbox a) => (Int -> a -> b -> b) -> b -> U.MVector (PrimState m) a -> m b
m584 = UM.ifoldr

m585 :: (PrimMonad m, U.Unbox a) => (Int -> a -> b -> b) -> b -> U.MVector (PrimState m) a -> m b
m585 = UM.ifoldr'

m586 :: (PrimMonad m, U.Unbox a) => (Int -> a -> b -> m b) -> b -> U.MVector (PrimState m) a -> m b
m586 = UM.ifoldrM

m587 :: (PrimMonad m, U.Unbox a) => (Int -> a -> b -> m b) -> b -> U.MVector (PrimState m) a -> m b
m587 = UM.ifoldrM'

m588 :: (PrimMonad m, U.Unbox a) => U.MVector (PrimState m) a -> (Int -> a -> m b) -> m ()
m588 = UM.iforM_

m589 :: (PrimMonad m, U.Unbox a) => (Int -> a -> m b) -> U.MVector (PrimState m) a -> m ()
m589 = UM.imapM_

m590 :: U.Unbox a => U.MVector s a -> U.MVector s a
m590 = UM.init

m591 :: U.Unbox a => U.MVector s a -> Int
m591 = UM.length

m592 :: (PrimMonad m, U.Unbox a) => (a -> m b) -> U.MVector (PrimState m) a -> m ()
m592 = UM.mapM_

m593 :: (PrimMonad m, U.Unbox a) => U.MVector (PrimState m) a -> (a -> a) -> Int -> m ()
m593 = UM.modify

m594 :: (PrimMonad m, U.Unbox a) => U.MVector (PrimState m) a -> (a -> m a) -> Int -> m ()
m594 = UM.modifyM

m595 :: (PrimMonad m, U.Unbox a) => U.MVector (PrimState m) a -> U.MVector (PrimState m) a -> m ()
m595 = UM.move

m596 :: (PrimMonad m, U.Unbox a) => Int -> m (U.MVector (PrimState m) a)
m596 = UM.new

m597 :: (PrimMonad m, Ord e, U.Unbox e) => U.MVector (PrimState m) e -> m Bool
m597 = UM.nextPermutation

m598 :: (PrimMonad m, U.Unbox e) => (e -> e -> Ordering) -> U.MVector (PrimState m) e -> m Bool
m598 = UM.nextPermutationBy

m599 :: U.Unbox a => U.MVector s a -> Bool
m599 = UM.null

m600 :: U.Unbox a => U.MVector s a -> U.MVector s a -> Bool
m600 = UM.overlaps

m601 :: (PrimMonad m, Ord e, U.Unbox e) => U.MVector (PrimState m) e -> m Bool
m601 = UM.prevPermutation

m602 :: (PrimMonad m, U.Unbox e) => (e -> e -> Ordering) -> U.MVector (PrimState m) e -> m Bool
m602 = UM.prevPermutationBy

m603 :: (PrimMonad m, U.Unbox a) => U.MVector (PrimState m) a -> Int -> m a
m603 = UM.read

m604 :: (PrimMonad m, U.Unbox a) => U.MVector (PrimState m) a -> Int -> m (Maybe a)
m604 = UM.readMaybe

m605 :: (PrimMonad m, U.Unbox a) => Int -> a -> m (U.MVector (PrimState m) a)
m605 = UM.replicate

m606 :: (PrimMonad m, U.Unbox a) => Int -> m a -> m (U.MVector (PrimState m) a)
m606 = UM.replicateM

m607 :: (PrimMonad m, U.Unbox a) => U.MVector (PrimState m) a -> a -> m ()
m607 = UM.set

m608 :: U.Unbox a => Int -> Int -> U.MVector s a -> U.MVector s a
m608 = UM.slice

m609 :: U.Unbox a => Int -> U.MVector s a -> (U.MVector s a, U.MVector s a)
m609 = UM.splitAt

m610 :: (PrimMonad m, U.Unbox a) => U.MVector (PrimState m) a -> Int -> Int -> m ()
m610 = UM.swap

m611 :: U.Unbox a => U.MVector s a -> U.MVector s a
m611 = UM.tail

m612 :: U.Unbox a => Int -> U.MVector s a -> U.MVector s a
m612 = UM.take

m613 :: (PrimMonad m, U.Unbox a) => U.MVector (PrimState m) a -> U.MVector (PrimState m) a -> m ()
m613 = UM.unsafeCopy

m614 :: U.Unbox a => Int -> U.MVector s a -> U.MVector s a
m614 = UM.unsafeDrop

m615 :: (PrimMonad m, U.Unbox a) => U.MVector (PrimState m) a -> Int -> a -> m a
m615 = UM.unsafeExchange

m616 :: (PrimMonad m, U.Unbox a) => U.MVector (PrimState m) a -> Int -> m (U.MVector (PrimState m) a)
m616 = UM.unsafeGrow

m617 :: U.Unbox a => U.MVector s a -> U.MVector s a
m617 = UM.unsafeInit

m618 :: (PrimMonad m, U.Unbox a) => U.MVector (PrimState m) a -> (a -> a) -> Int -> m ()
m618 = UM.unsafeModify

m619 :: (PrimMonad m, U.Unbox a) => U.MVector (PrimState m) a -> (a -> m a) -> Int -> m ()
m619 = UM.unsafeModifyM

m620 :: (PrimMonad m, U.Unbox a) => U.MVector (PrimState m) a -> U.MVector (PrimState m) a -> m ()
m620 = UM.unsafeMove

m621 :: (PrimMonad m, U.Unbox a) => Int -> m (U.MVector (PrimState m) a)
m621 = UM.unsafeNew

m622 :: (PrimMonad m, U.Unbox a) => U.MVector (PrimState m) a -> Int -> m a
m622 = UM.unsafeRead

m623 :: U.Unbox a => Int -> Int -> U.MVector s a -> U.MVector s a
m623 = UM.unsafeSlice

m624 :: (PrimMonad m, U.Unbox a) => U.MVector (PrimState m) a -> Int -> Int -> m ()
m624 = UM.unsafeSwap

m625 :: U.Unbox a => U.MVector s a -> U.MVector s a
m625 = UM.unsafeTail

m626 :: U.Unbox a => Int -> U.MVector s a -> U.MVector s a
m626 = UM.unsafeTake

m627 :: (PrimMonad m, U.Unbox a) => U.MVector (PrimState m) a -> Int -> a -> m ()
m627 = UM.unsafeWrite

m628 :: (U.Unbox a, U.Unbox b) => U.MVector s (a, b) -> (U.MVector s a, U.MVector s b)
m628 = UM.unzip

m629 :: (U.Unbox a, U.Unbox b, U.Unbox c) => U.MVector s (a, b, c) -> (U.MVector s a, U.MVector s b, U.MVector s c)
m629 = UM.unzip3

m630 :: (U.Unbox a, U.Unbox b, U.Unbox c, U.Unbox d) => U.MVector s (a, b, c, d) -> (U.MVector s a, U.MVector s b, U.MVector s c, U.MVector s d)
m630 = UM.unzip4

m631 :: (U.Unbox a, U.Unbox b, U.Unbox c, U.Unbox d, U.Unbox e) => U.MVector s (a, b, c, d, e) -> (U.MVector s a, U.MVector s b, U.MVector s c, U.MVector s d, U.MVector s e)
m631 = UM.unzip5

m632 :: (U.Unbox a, U.Unbox b, U.Unbox c, U.Unbox d, U.Unbox e, U.Unbox f) => U.MVector s (a, b, c, d, e, f) -> (U.MVector s a, U.MVector s b, U.MVector s c, U.MVector s d, U.MVector s e, U.MVector s f)
m632 = UM.unzip6

m633 :: (PrimMonad m, U.Unbox a) => U.MVector (PrimState m) a -> Int -> a -> m ()
m633 = UM.write

m634 :: (U.Unbox a, U.Unbox b) => U.MVector s a -> U.MVector s b -> U.MVector s (a, b)
m634 = UM.zip

m635 :: (U.Unbox a, U.Unbox b, U.Unbox c) => U.MVector s a -> U.MVector s b -> U.MVector s c -> U.MVector s (a, b, c)
m635 = UM.zip3

m636 :: (U.Unbox a, U.Unbox b, U.Unbox c, U.Unbox d) => U.MVector s a -> U.MVector s b -> U.MVector s c -> U.MVector s d -> U.MVector s (a, b, c, d)
m636 = UM.zip4

m637 :: (U.Unbox a, U.Unbox b, U.Unbox c, U.Unbox d, U.Unbox e) => U.MVector s a -> U.MVector s b -> U.MVector s c -> U.MVector s d -> U.MVector s e -> U.MVector s (a, b, c, d, e)
m637 = UM.zip5

m638 :: (U.Unbox a, U.Unbox b, U.Unbox c, U.Unbox d, U.Unbox e, U.Unbox f) => U.MVector s a -> U.MVector s b -> U.MVector s c -> U.MVector s d -> U.MVector s e -> U.MVector s f -> U.MVector s (a, b, c, d, e, f)
m638 = UM.zip6

main :: IO ()
main = putStrLn "names"
