-- Data.Semigroup (ADR 0069, ADR 0197).
module Data.Semigroup
  ( Semigroup (..)
  , stimesMonoid
  , stimesIdempotent
  , stimesIdempotentMonoid
  , mtimesDefault
  , Min (..)
  , Max (..)
  , First (..)
  , Last (..)
  , WrappedMonoid (..)
  , Dual (..)
  , Endo (..)
  , All (..)
  , Any (..)
  , Sum (..)
  , Product (..)
  , diff
  , cycle1
  , Arg (..)
  , ArgMin
  , ArgMax
  ) where

import Data.Bifoldable (Bifoldable (..))
import Data.Bifunctor (Bifunctor (..))
import Data.Bitraversable (Bitraversable (..))
import GHC.Internal.Data.Semigroup.Internal
import Prelude

cycle1 :: Semigroup m => m -> m
cycle1 xs = xs'
  where
    xs' = xs <> xs'

diff :: Semigroup m => m -> Endo m
diff x = Endo (x <>)

mtimesDefault :: (Integral b, Monoid a) => b -> a -> a
mtimesDefault n x
  | n == 0 = mempty
  | otherwise = stimes n x

newtype Min a = Min { getMin :: a } deriving (Eq, Ord, Show)

instance Ord a => Semigroup (Min a) where
  Min x <> Min y = Min (min x y)
  stimes = stimesIdempotent

instance (Ord a, Bounded a) => Monoid (Min a) where
  mempty = Min maxBound
  mconcat = foldl' (<>) mempty

instance Foldable Min where
  foldMap f (Min x) = f x

instance Bounded a => Bounded (Min a) where
  minBound = Min minBound
  maxBound = Min maxBound

instance Enum a => Enum (Min a) where
  succ (Min x) = Min (succ x)
  pred (Min x) = Min (pred x)
  toEnum n = Min (toEnum n)
  fromEnum (Min x) = fromEnum x
  enumFrom (Min x) = map Min (enumFrom x)
  enumFromThen (Min x) (Min y) = map Min (enumFromThen x y)
  enumFromTo (Min x) (Min y) = map Min (enumFromTo x y)
  enumFromThenTo (Min x) (Min y) (Min z) = map Min (enumFromThenTo x y z)

instance Num a => Num (Min a) where
  Min x + Min y = Min (x + y)
  Min x - Min y = Min (x - y)
  Min x * Min y = Min (x * y)
  negate (Min x) = Min (negate x)
  abs (Min x) = Min (abs x)
  signum (Min x) = Min (signum x)
  fromInteger n = Min (fromInteger n)

instance Functor Min where
  fmap f (Min x) = Min (f x)

instance Applicative Min where
  pure = Min
  Min f <*> Min x = Min (f x)
  liftA2 f (Min x) (Min y) = Min (f x y)
  a <* _ = a
  _ *> a = a

instance Monad Min where
  Min x >>= k = k x
  (>>) = (*>)

instance Traversable Min where
  traverse f (Min x) = fmap Min (f x)

newtype Max a = Max { getMax :: a } deriving (Eq, Ord, Show)

instance Ord a => Semigroup (Max a) where
  Max x <> Max y = Max (max x y)
  stimes = stimesIdempotent

instance (Ord a, Bounded a) => Monoid (Max a) where
  mempty = Max minBound
  mconcat = foldl' (<>) mempty

instance Foldable Max where
  foldMap f (Max x) = f x

instance Bounded a => Bounded (Max a) where
  minBound = Max minBound
  maxBound = Max maxBound

instance Enum a => Enum (Max a) where
  succ (Max x) = Max (succ x)
  pred (Max x) = Max (pred x)
  toEnum n = Max (toEnum n)
  fromEnum (Max x) = fromEnum x
  enumFrom (Max x) = map Max (enumFrom x)
  enumFromThen (Max x) (Max y) = map Max (enumFromThen x y)
  enumFromTo (Max x) (Max y) = map Max (enumFromTo x y)
  enumFromThenTo (Max x) (Max y) (Max z) = map Max (enumFromThenTo x y z)

instance Num a => Num (Max a) where
  Max x + Max y = Max (x + y)
  Max x - Max y = Max (x - y)
  Max x * Max y = Max (x * y)
  negate (Max x) = Max (negate x)
  abs (Max x) = Max (abs x)
  signum (Max x) = Max (signum x)
  fromInteger n = Max (fromInteger n)

instance Functor Max where
  fmap f (Max x) = Max (f x)

instance Applicative Max where
  pure = Max
  Max f <*> Max x = Max (f x)
  liftA2 f (Max x) (Max y) = Max (f x y)
  a <* _ = a
  _ *> a = a

instance Monad Max where
  Max x >>= k = k x
  (>>) = (*>)

instance Traversable Max where
  traverse f (Max x) = fmap Max (f x)

newtype First a = First { getFirst :: a } deriving (Eq, Ord, Show)

instance Semigroup (First a) where
  a <> _ = a
  stimes = stimesIdempotent
  sconcat (x :| _) = x

instance Foldable First where
  foldMap f (First x) = f x

instance Bounded a => Bounded (First a) where
  minBound = First minBound
  maxBound = First maxBound

instance Enum a => Enum (First a) where
  succ (First x) = First (succ x)
  pred (First x) = First (pred x)
  toEnum n = First (toEnum n)
  fromEnum (First x) = fromEnum x
  enumFrom (First x) = map First (enumFrom x)
  enumFromThen (First x) (First y) = map First (enumFromThen x y)
  enumFromTo (First x) (First y) = map First (enumFromTo x y)
  enumFromThenTo (First x) (First y) (First z) = map First (enumFromThenTo x y z)

instance Functor First where
  fmap f (First x) = First (f x)

instance Applicative First where
  pure = First
  First f <*> First x = First (f x)
  liftA2 f (First x) (First y) = First (f x y)
  a <* _ = a
  _ *> a = a

instance Monad First where
  First x >>= k = k x
  (>>) = (*>)

instance Traversable First where
  traverse f (First x) = fmap First (f x)

newtype Last a = Last { getLast :: a } deriving (Eq, Ord, Show)

instance Semigroup (Last a) where
  _ <> b = b
  stimes = stimesIdempotent

instance Foldable Last where
  foldMap f (Last x) = f x

instance Bounded a => Bounded (Last a) where
  minBound = Last minBound
  maxBound = Last maxBound

instance Enum a => Enum (Last a) where
  succ (Last x) = Last (succ x)
  pred (Last x) = Last (pred x)
  toEnum n = Last (toEnum n)
  fromEnum (Last x) = fromEnum x
  enumFrom (Last x) = map Last (enumFrom x)
  enumFromThen (Last x) (Last y) = map Last (enumFromThen x y)
  enumFromTo (Last x) (Last y) = map Last (enumFromTo x y)
  enumFromThenTo (Last x) (Last y) (Last z) = map Last (enumFromThenTo x y z)

instance Functor Last where
  fmap f (Last x) = Last (f x)

instance Applicative Last where
  pure = Last
  Last f <*> Last x = Last (f x)
  liftA2 f (Last x) (Last y) = Last (f x y)
  a <* _ = a
  _ *> a = a

instance Monad Last where
  Last x >>= k = k x
  (>>) = (*>)

instance Traversable Last where
  traverse f (Last x) = fmap Last (f x)

newtype WrappedMonoid m = WrapMonoid { unwrapMonoid :: m } deriving (Eq, Ord, Show)

instance Monoid m => Semigroup (WrappedMonoid m) where
  WrapMonoid x <> WrapMonoid y = WrapMonoid (x `mappend` y)

instance Monoid m => Monoid (WrappedMonoid m) where
  mempty = WrapMonoid mempty
  mconcat xs = WrapMonoid (mconcat (map unwrapMonoid xs))

instance Bounded m => Bounded (WrappedMonoid m) where
  minBound = WrapMonoid minBound
  maxBound = WrapMonoid maxBound

instance Enum m => Enum (WrappedMonoid m) where
  succ (WrapMonoid x) = WrapMonoid (succ x)
  pred (WrapMonoid x) = WrapMonoid (pred x)
  toEnum n = WrapMonoid (toEnum n)
  fromEnum (WrapMonoid x) = fromEnum x
  enumFrom (WrapMonoid x) = map WrapMonoid (enumFrom x)
  enumFromThen (WrapMonoid x) (WrapMonoid y) = map WrapMonoid (enumFromThen x y)
  enumFromTo (WrapMonoid x) (WrapMonoid y) = map WrapMonoid (enumFromTo x y)
  enumFromThenTo (WrapMonoid x) (WrapMonoid y) (WrapMonoid z) = map WrapMonoid (enumFromThenTo x y z)

-- A value for the order, and one that goes with it.
data Arg a b = Arg a b deriving Show

type ArgMin a b = Min (Arg a b)

type ArgMax a b = Max (Arg a b)

instance Functor (Arg a) where
  fmap f (Arg x a) = Arg x (f a)

instance Foldable (Arg a) where
  foldMap f (Arg _ a) = f a

instance Traversable (Arg a) where
  traverse f (Arg x a) = fmap (Arg x) (f a)

instance Eq a => Eq (Arg a b) where
  Arg a _ == Arg b _ = a == b

instance Ord a => Ord (Arg a b) where
  compare (Arg a _) (Arg b _) = compare a b
  min x@(Arg a _) y@(Arg b _)
    | a <= b = x
    | otherwise = y
  max x@(Arg a _) y@(Arg b _)
    | a >= b = x
    | otherwise = y

instance Bifunctor Arg where
  bimap f g (Arg a b) = Arg (f a) (g b)

instance Bifoldable Arg where
  bifoldMap f g (Arg a b) = f a <> g b

instance Bitraversable Arg where
  bitraverse f g (Arg a b) = liftA2 Arg (f a) (g b)
