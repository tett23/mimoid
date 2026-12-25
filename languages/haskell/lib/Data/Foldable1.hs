-- Foldable structures with at least one element (ADR 0200), from base 4.20.2.0.
module Data.Foldable1 (
    Foldable1(..),
    foldr1, foldr1',
    foldl1, foldl1',
    intercalate1,
    foldrM1,
    foldlM1,
    foldrMapM1,
    foldlMapM1,
    maximumBy,
    minimumBy,
    ) where

import Prelude hiding (foldl1, foldr1, head, last, maximum, minimum)

import Control.Monad (foldM)
import Data.Complex (Complex (..))
import Data.Functor.Compose (Compose (..))
import Data.Functor.Identity (Identity (..))
import qualified Data.Functor.Product as Functor
import qualified Data.Functor.Sum as Functor
import Data.List.NonEmpty (NonEmpty (..))
import qualified Data.List.NonEmpty as NE
import qualified Data.Monoid as Mon
import Data.Ord (Down (..))
import Data.Semigroup (Dual (..), First (..), Last (..), Max (..), Min (..), Product (..), Sum (..))
import Data.Tuple (Solo (..))

class Foldable t => Foldable1 t where
    {-# MINIMAL foldMap1 | foldrMap1 #-}

    fold1 :: Semigroup m => t m -> m
    fold1 = foldMap1 id

    foldMap1 :: Semigroup m => (a -> m) -> t a -> m
    foldMap1 f = foldrMap1 f (\a m -> f a <> m)

    foldMap1' :: Semigroup m => (a -> m) -> t a -> m
    foldMap1' f = foldlMap1' f (\m a -> m <> f a)

    toNonEmpty :: t a -> NonEmpty a
    toNonEmpty = runNonEmptyDList . foldMap1 singleton

    maximum :: Ord a => t a -> a
    maximum = unMaxOf . foldMap1' MaxOf

    minimum :: Ord a => t a -> a
    minimum = unMinOf . foldMap1' MinOf

    head :: t a -> a
    head = getFirst . foldMap1 First

    last :: t a -> a
    last = getLast . foldMap1 Last

    foldrMap1 :: (a -> b) -> (a -> b -> b) -> t a -> b
    foldrMap1 f g xs =
        appFromMaybe (foldMap1 (FromMaybe . h) xs) Nothing
      where
        h a Nothing  = f a
        h a (Just b) = g a b

    foldlMap1' :: (a -> b) -> (b -> a -> b) -> t a -> b
    foldlMap1' f g xs =
        foldrMap1 f' g' xs SNothing
      where
        f' a SNothing  = f a
        f' a (SJust b) = g b a

        g' a x SNothing  = x $! SJust (f a)
        g' a x (SJust b) = x $! SJust (g b a)

    foldlMap1 :: (a -> b) -> (b -> a -> b) -> t a -> b
    foldlMap1 f g xs =
        appFromMaybe (getDual (foldMap1 (Dual . FromMaybe . h) xs)) Nothing
      where
        h a Nothing  = f a
        h a (Just b) = g b a

    foldrMap1' :: (a -> b) -> (a -> b -> b) -> t a -> b
    foldrMap1' f g xs =
        foldlMap1 f' g' xs SNothing
      where
        f' a SNothing  = f a
        f' a (SJust b) = g a b

        g' bb a SNothing  = bb $! SJust (f a)
        g' bb a (SJust b) = bb $! SJust (g a b)

foldr1 :: Foldable1 t => (a -> a -> a) -> t a -> a
foldr1 = foldrMap1 id

foldr1' :: Foldable1 t => (a -> a -> a) -> t a -> a
foldr1' = foldrMap1' id

foldl1 :: Foldable1 t => (a -> a -> a) -> t a -> a
foldl1 = foldlMap1 id

foldl1' :: Foldable1 t => (a -> a -> a) -> t a -> a
foldl1' = foldlMap1' id

intercalate1 :: (Foldable1 t, Semigroup m) => m -> t m -> m
intercalate1 = flip intercalateMap1 id

intercalateMap1 :: (Foldable1 t, Semigroup m) => m -> (a -> m) -> t a -> m
intercalateMap1 j f = flip joinee j . foldMap1 (JoinWith . const . f)

foldrM1 :: (Foldable1 t, Monad m) => (a -> a -> m a) -> t a -> m a
foldrM1 = foldrMapM1 return

foldrMapM1 :: (Foldable1 t, Monad m) => (a -> m b) -> (a -> b -> m b) -> t a -> m b
foldrMapM1 g f = go . toNonEmpty
  where
    go (e:|es) =
      case es of
        []   -> g e
        x:xs -> f e =<< go (x:|xs)

foldlM1 :: (Foldable1 t, Monad m) => (a -> a -> m a) -> t a -> m a
foldlM1 = foldlMapM1 return

foldlMapM1 :: (Foldable1 t, Monad m) => (a -> m b) -> (b -> a -> m b) -> t a -> m b
foldlMapM1 g f t = g x >>= \y -> foldM f y xs
  where x:|xs = toNonEmpty t

maximumBy :: Foldable1 t => (a -> a -> Ordering) -> t a -> a
maximumBy cmp = foldl1' max'
  where max' x y = case cmp x y of
                        GT -> x
                        _  -> y

minimumBy :: Foldable1 t => (a -> a -> Ordering) -> t a -> a
minimumBy cmp = foldl1' min'
  where min' x y = case cmp x y of
                        GT -> y
                        _  -> x

-- `Max` and `Min` of Data.Semigroup.
newtype MaxOf a = MaxOf { unMaxOf :: a }

instance Ord a => Semigroup (MaxOf a) where
  MaxOf x <> MaxOf y = MaxOf (max x y)

newtype MinOf a = MinOf { unMinOf :: a }

instance Ord a => Semigroup (MinOf a) where
  MinOf x <> MinOf y = MinOf (min x y)

newtype NonEmptyDList a = NEDL { unNEDL :: [a] -> NonEmpty a }

instance Semigroup (NonEmptyDList a) where
  xs <> ys = NEDL (unNEDL xs . NE.toList . unNEDL ys)
  
singleton :: a -> NonEmptyDList a
singleton x = NEDL (x :|)

runNonEmptyDList :: NonEmptyDList a -> NonEmpty a
runNonEmptyDList = ($ []) . unNEDL

newtype FromMaybe b = FromMaybe { appFromMaybe :: Maybe b -> b }

instance Semigroup (FromMaybe b) where
    FromMaybe f <> FromMaybe g = FromMaybe (f . Just . g)

data SMaybe a = SNothing | SJust !a

newtype JoinWith a = JoinWith {joinee :: (a -> a)}

instance Semigroup a => Semigroup (JoinWith a) where
  JoinWith a <> JoinWith b = JoinWith $ \j -> a j <> j <> b j

instance Foldable1 NonEmpty where
    foldMap1 f (x :| xs) = go (f x) xs where
        go y [] = y
        go y (z : zs) = y <> go (f z) zs

    foldMap1' f (x :| xs) = foldl' (\m y -> m <> f y) (f x) xs

    toNonEmpty = id

    foldrMap1 g f (x :| xs) = go x xs where
        go y [] = g y
        go y (z : zs) = f y (go z zs)

    foldlMap1  g f (x :| xs) = foldl f (g x) xs
    foldlMap1' g f (x :| xs) = let gx = g x in gx `seq` foldl' f gx xs

    head = NE.head
    last = NE.last

instance Foldable1 ((,) a) where
    foldMap1 f (_, y) = f y
    toNonEmpty (_, x) = x :| []
    minimum (_, x) = x
    maximum (_, x) = x
    head (_, x) = x
    last (_, x) = x

instance Foldable1 Solo where
    foldMap1 f (MkSolo y) = f y
    toNonEmpty (MkSolo x) = x :| []
    minimum (MkSolo x) = x
    maximum (MkSolo x) = x
    head (MkSolo x) = x
    last (MkSolo x) = x

instance Foldable1 Complex where
    foldMap1 f (x :+ y) = f x <> f y

    toNonEmpty (x :+ y) = x :| y : []

instance Foldable1 Identity where
    foldMap1 f (Identity x) = f x
    foldrMap1 g _ (Identity x) = g x
    foldrMap1' g _ (Identity x) = g x
    foldlMap1 g _ (Identity x) = g x
    foldlMap1' g _ (Identity x) = g x
    toNonEmpty (Identity x) = x :| []
    head (Identity x) = x
    last (Identity x) = x
    minimum (Identity x) = x
    maximum (Identity x) = x

instance Foldable1 Down where
    foldMap1 f (Down x) = f x

instance Foldable1 Dual where
    foldMap1 f (Dual x) = f x

instance Foldable1 Sum where
    foldMap1 f (Sum x) = f x

instance Foldable1 Product where
    foldMap1 f (Product x) = f x

instance Foldable1 First where
    foldMap1 f (First x) = f x

instance Foldable1 Last where
    foldMap1 f (Last x) = f x

instance Foldable1 Min where
    foldMap1 f (Min x) = f x

instance Foldable1 Max where
    foldMap1 f (Max x) = f x

instance Foldable1 f => Foldable1 (Mon.Alt f) where
    fold1 (Mon.Alt t) = fold1 t
    foldMap1 f (Mon.Alt t) = foldMap1 f t
    foldMap1' f (Mon.Alt t) = foldMap1' f t
    toNonEmpty (Mon.Alt t) = toNonEmpty t
    maximum (Mon.Alt t) = maximum t
    minimum (Mon.Alt t) = minimum t
    head (Mon.Alt t) = head t
    last (Mon.Alt t) = last t
    foldrMap1 g f (Mon.Alt t) = foldrMap1 g f t
    foldlMap1' g f (Mon.Alt t) = foldlMap1' g f t
    foldlMap1 g f (Mon.Alt t) = foldlMap1 g f t
    foldrMap1' g f (Mon.Alt t) = foldrMap1' g f t

instance Foldable1 f => Foldable1 (Mon.Ap f) where
    fold1 (Mon.Ap t) = fold1 t
    foldMap1 f (Mon.Ap t) = foldMap1 f t
    foldMap1' f (Mon.Ap t) = foldMap1' f t
    toNonEmpty (Mon.Ap t) = toNonEmpty t
    maximum (Mon.Ap t) = maximum t
    minimum (Mon.Ap t) = minimum t
    head (Mon.Ap t) = head t
    last (Mon.Ap t) = last t
    foldrMap1 g f (Mon.Ap t) = foldrMap1 g f t
    foldlMap1' g f (Mon.Ap t) = foldlMap1' g f t
    foldlMap1 g f (Mon.Ap t) = foldlMap1 g f t
    foldrMap1' g f (Mon.Ap t) = foldrMap1' g f t

instance (Foldable1 f, Foldable1 g) => Foldable1 (Functor.Product f g) where
    foldMap1 f (Functor.Pair x y)    = foldMap1 f x <> foldMap1 f y
    foldrMap1 g f (Functor.Pair x y) = foldr f (foldrMap1 g f y) x
    head (Functor.Pair x _) = head x
    last (Functor.Pair _ y) = last y

instance (Foldable1 f, Foldable1 g) => Foldable1 (Functor.Sum f g) where
    foldMap1 f (Functor.InL x) = foldMap1 f x
    foldMap1 f (Functor.InR y) = foldMap1 f y
    foldrMap1 g f (Functor.InL x) = foldrMap1 g f x
    foldrMap1 g f (Functor.InR y) = foldrMap1 g f y
    toNonEmpty (Functor.InL x) = toNonEmpty x
    toNonEmpty (Functor.InR y) = toNonEmpty y
    head (Functor.InL x) = head x
    head (Functor.InR y) = head y
    last (Functor.InL x) = last x
    last (Functor.InR y) = last y
    minimum (Functor.InL x) = minimum x
    minimum (Functor.InR y) = minimum y
    maximum (Functor.InL x) = maximum x
    maximum (Functor.InR y) = maximum y

instance (Foldable1 f, Foldable1 g) => Foldable1 (Compose f g) where
    foldMap1 f (Compose t) = foldMap1 (foldMap1 f) t
    foldrMap1 f g (Compose t) = foldrMap1 (foldrMap1 f g) (\xs x -> foldr g x xs) t
    head (Compose t) = head (head t)
    last (Compose t) = last (last t)
