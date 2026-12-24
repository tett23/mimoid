{-# LANGUAGE ScopedTypeVariables #-}
module Main where
import Control.Applicative (Alternative)
import Data.Foldable1 (Foldable1)
import qualified Data.Foldable1 as F
import Data.List.NonEmpty (NonEmpty)
import qualified Data.List.NonEmpty as N
import Data.Semigroup (Semigroup)
import qualified Data.Semigroup as S

-- Every name that the modules export in GHC 9.10.3, at its type there (ADR 0200).

x1 :: a -> [a] -> NonEmpty a
x1 = (N.:|)

x2 :: (a -> b) -> NonEmpty a -> NonEmpty b
x2 = N.map

x3 :: a -> NonEmpty a -> NonEmpty a
x3 = N.intersperse

x4 :: Foldable f => (b -> a -> b) -> b -> f a -> NonEmpty b
x4 = N.scanl

x5 :: Foldable f => (a -> b -> b) -> b -> f a -> NonEmpty b
x5 = N.scanr

x6 :: (a -> a -> a) -> NonEmpty a -> NonEmpty a
x6 = N.scanl1

x7 :: (a -> a -> a) -> NonEmpty a -> NonEmpty a
x7 = N.scanr1

x8 :: NonEmpty (NonEmpty a) -> NonEmpty (NonEmpty a)
x8 = N.transpose

x9 :: (a -> a -> Ordering) -> NonEmpty a -> NonEmpty a
x9 = N.sortBy

x10 :: Ord o => (a -> o) -> NonEmpty a -> NonEmpty a
x10 = N.sortWith

x11 :: NonEmpty a -> Int
x11 = N.length

x12 :: NonEmpty a -> a
x12 = N.head

x13 :: NonEmpty a -> [a]
x13 = N.tail

x14 :: NonEmpty a -> a
x14 = N.last

x15 :: NonEmpty a -> [a]
x15 = N.init

x16 :: a -> NonEmpty a
x16 = N.singleton

x17 :: a -> NonEmpty a -> NonEmpty a
x17 = (N.<|)

x18 :: a -> NonEmpty a -> NonEmpty a
x18 = N.cons

x19 :: NonEmpty a -> (a, Maybe (NonEmpty a))
x19 = N.uncons

x20 :: (a -> (b, Maybe a)) -> a -> NonEmpty b
x20 = N.unfoldr

x21 :: Ord a => NonEmpty a -> NonEmpty a
x21 = N.sort

x22 :: Ord b => (a -> b) -> NonEmpty a -> NonEmpty a
x22 = N.sortOn

x23 :: NonEmpty a -> NonEmpty a
x23 = N.reverse

x24 :: Foldable f => f a -> NonEmpty [a]
x24 = N.inits

x25 :: NonEmpty a -> NonEmpty (NonEmpty a)
x25 = N.inits1

x26 :: Foldable f => f a -> NonEmpty [a]
x26 = N.tails

x27 :: NonEmpty a -> NonEmpty (NonEmpty a)
x27 = N.tails1

x28 :: NonEmpty a -> NonEmpty a -> NonEmpty a
x28 = N.append

x29 :: NonEmpty a -> [a] -> NonEmpty a
x29 = N.appendList

x30 :: [a] -> NonEmpty a -> NonEmpty a
x30 = N.prependList

x31 :: (a -> a) -> a -> NonEmpty a
x31 = N.iterate

x32 :: a -> NonEmpty a
x32 = N.repeat

x33 :: NonEmpty a -> NonEmpty a
x33 = N.cycle

x34 :: (a -> (b, Maybe a)) -> a -> NonEmpty b
x34 = N.unfold

x35 :: (Foldable f, Ord a) => a -> f a -> NonEmpty a
x35 = N.insert

x36 :: Alternative f => f a -> f (NonEmpty a)
x36 = N.some1

x37 :: Int -> NonEmpty a -> [a]
x37 = N.take

x38 :: Int -> NonEmpty a -> [a]
x38 = N.drop

x39 :: Int -> NonEmpty a -> ([a], [a])
x39 = N.splitAt

x40 :: (a -> Bool) -> NonEmpty a -> [a]
x40 = N.takeWhile

x41 :: (a -> Bool) -> NonEmpty a -> [a]
x41 = N.dropWhile

x42 :: (a -> Bool) -> NonEmpty a -> ([a], [a])
x42 = N.span

x43 :: (a -> Bool) -> NonEmpty a -> ([a], [a])
x43 = N.break

x44 :: (a -> Bool) -> NonEmpty a -> [a]
x44 = N.filter

x45 :: (a -> Bool) -> NonEmpty a -> ([a], [a])
x45 = N.partition

x46 :: (Foldable f, Eq a) => f a -> [NonEmpty a]
x46 = N.group

x47 :: Foldable f => (a -> a -> Bool) -> f a -> [NonEmpty a]
x47 = N.groupBy

x48 :: (Foldable f, Eq b) => (a -> b) -> f a -> [NonEmpty a]
x48 = N.groupWith

x49 :: Ord b => (a -> b) -> [a] -> [NonEmpty a]
x49 = N.groupAllWith

x50 :: Eq a => NonEmpty a -> NonEmpty (NonEmpty a)
x50 = N.group1

x51 :: (a -> a -> Bool) -> NonEmpty a -> NonEmpty (NonEmpty a)
x51 = N.groupBy1

x52 :: Eq b => (a -> b) -> NonEmpty a -> NonEmpty (NonEmpty a)
x52 = N.groupWith1

x53 :: Ord b => (a -> b) -> NonEmpty a -> NonEmpty (NonEmpty a)
x53 = N.groupAllWith1

x54 :: [a] -> NonEmpty [a]
x54 = N.permutations

x55 :: NonEmpty a -> NonEmpty (NonEmpty a)
x55 = N.permutations1

x56 :: Eq a => [a] -> NonEmpty a -> Bool
x56 = N.isPrefixOf

x57 :: Eq a => NonEmpty a -> NonEmpty a
x57 = N.nub

x58 :: (a -> a -> Bool) -> NonEmpty a -> NonEmpty a
x58 = N.nubBy

x59 :: NonEmpty a -> Int -> a
x59 = (N.!!)

x60 :: NonEmpty a -> NonEmpty b -> NonEmpty (a, b)
x60 = N.zip

x61 :: (a -> b -> c) -> NonEmpty a -> NonEmpty b -> NonEmpty c
x61 = N.zipWith

x62 :: Functor f => f (a, b) -> (f a, f b)
x62 = N.unzip

x63 :: [a] -> NonEmpty a
x63 = N.fromList

x64 :: NonEmpty a -> [a]
x64 = N.toList

x65 :: [a] -> Maybe (NonEmpty a)
x65 = N.nonEmpty

x66 :: NonEmpty Bool -> Bool
x66 = N.xor

x67 :: (Foldable1 t, Semigroup m) => t m -> m
x67 = F.fold1

x68 :: (Foldable1 t, Semigroup m) => (a -> m) -> t a -> m
x68 = F.foldMap1

x69 :: (Foldable1 t, Semigroup m) => (a -> m) -> t a -> m
x69 = F.foldMap1'

x70 :: Foldable1 t => t a -> NonEmpty a
x70 = F.toNonEmpty

x71 :: (Foldable1 t, Ord a) => t a -> a
x71 = F.maximum

x72 :: (Foldable1 t, Ord a) => t a -> a
x72 = F.minimum

x73 :: Foldable1 t => t a -> a
x73 = F.head

x74 :: Foldable1 t => t a -> a
x74 = F.last

x75 :: Foldable1 t => (a -> b) -> (a -> b -> b) -> t a -> b
x75 = F.foldrMap1

x76 :: Foldable1 t => (a -> b) -> (b -> a -> b) -> t a -> b
x76 = F.foldlMap1'

x77 :: Foldable1 t => (a -> b) -> (b -> a -> b) -> t a -> b
x77 = F.foldlMap1

x78 :: Foldable1 t => (a -> b) -> (a -> b -> b) -> t a -> b
x78 = F.foldrMap1'

x79 :: Foldable1 t => (a -> a -> a) -> t a -> a
x79 = F.foldr1

x80 :: Foldable1 t => (a -> a -> a) -> t a -> a
x80 = F.foldr1'

x81 :: Foldable1 t => (a -> a -> a) -> t a -> a
x81 = F.foldl1

x82 :: Foldable1 t => (a -> a -> a) -> t a -> a
x82 = F.foldl1'

x83 :: (Foldable1 t, Semigroup m) => m -> t m -> m
x83 = F.intercalate1

x84 :: (Foldable1 t, Monad m) => (a -> a -> m a) -> t a -> m a
x84 = F.foldrM1

x85 :: (Foldable1 t, Monad m) => (a -> a -> m a) -> t a -> m a
x85 = F.foldlM1

x86 :: (Foldable1 t, Monad m) => (a -> m b) -> (a -> b -> m b) -> t a -> m b
x86 = F.foldrMapM1

x87 :: (Foldable1 t, Monad m) => (a -> m b) -> (b -> a -> m b) -> t a -> m b
x87 = F.foldlMapM1

x88 :: Foldable1 t => (a -> a -> Ordering) -> t a -> a
x88 = F.maximumBy

x89 :: Foldable1 t => (a -> a -> Ordering) -> t a -> a
x89 = F.minimumBy

main :: IO ()
main = print (N.head (N.fromList "a"))
