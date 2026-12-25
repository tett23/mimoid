-- Data.Monoid (ADR 0069, ADR 0197).
module Data.Monoid
  ( Monoid (..)
  , (<>)
  , All (..)
  , Any (..)
  , Sum (..)
  , Product (..)
  , First (..)
  , Last (..)
  , Endo (..)
  , Dual (..)
  , Alt (..)
  , Ap (..)
  ) where

import Control.Applicative (Alternative (..))
import Control.Monad (MonadPlus (..))
import GHC.Internal.Data.Semigroup.Internal

newtype First a = First { getFirst :: Maybe a } deriving (Eq, Ord, Show)

instance Semigroup (First a) where
  First Nothing <> b = b
  a <> _ = a
  stimes = stimesIdempotentMonoid
  sconcat (first :| rest) = case first of
    First Nothing -> mconcat rest
    _ -> first

instance Monoid (First a) where
  mempty = First Nothing

newtype Last a = Last { getLast :: Maybe a } deriving (Eq, Ord, Show)

instance Semigroup (Last a) where
  a <> Last Nothing = a
  _ <> b = b
  stimes = stimesIdempotentMonoid

instance Monoid (Last a) where
  mempty = Last Nothing

instance Functor First where
  fmap f (First x) = First (fmap f x)

instance Applicative First where
  pure x = First (Just x)
  First f <*> First x = First (f <*> x)
  liftA2 f (First x) (First y) = First (liftA2 f x y)

instance Monad First where
  First x >>= k = First (x >>= \a -> case k a of First y -> y)

instance Foldable First where
  foldMap f (First x) = foldMap f x

instance Traversable First where
  traverse f (First x) = fmap First (traverse f x)

instance Functor Last where
  fmap f (Last x) = Last (fmap f x)

instance Applicative Last where
  pure x = Last (Just x)
  Last f <*> Last x = Last (f <*> x)
  liftA2 f (Last x) (Last y) = Last (liftA2 f x y)

instance Monad Last where
  Last x >>= k = Last (x >>= \a -> case k a of Last y -> y)

instance Foldable Last where
  foldMap f (Last x) = foldMap f x

instance Traversable Last where
  traverse f (Last x) = fmap Last (traverse f x)

newtype Ap f a = Ap { getAp :: f a }

instance Eq (f a) => Eq (Ap f a) where
  Ap x == Ap y = x == y
  Ap x /= Ap y = x /= y

instance Ord (f a) => Ord (Ap f a) where
  compare (Ap x) (Ap y) = compare x y
  Ap x < Ap y = x < y
  Ap x <= Ap y = x <= y
  Ap x > Ap y = x > y
  Ap x >= Ap y = x >= y
  min (Ap x) (Ap y) = Ap (min x y)
  max (Ap x) (Ap y) = Ap (max x y)

instance Enum (f a) => Enum (Ap f a) where
  succ (Ap x) = Ap (succ x)
  pred (Ap x) = Ap (pred x)
  toEnum n = Ap (toEnum n)
  fromEnum (Ap x) = fromEnum x
  enumFrom (Ap x) = map Ap (enumFrom x)
  enumFromThen (Ap x) (Ap y) = map Ap (enumFromThen x y)
  enumFromTo (Ap x) (Ap y) = map Ap (enumFromTo x y)
  enumFromThenTo (Ap x) (Ap y) (Ap z) = map Ap (enumFromThenTo x y z)

instance Show (f a) => Show (Ap f a) where
  showsPrec d (Ap x) =
    showParen (d > 10) (showString "Ap {getAp = " . showsPrec 0 x . showString "}")

instance Functor f => Functor (Ap f) where
  fmap f (Ap x) = Ap (fmap f x)
  a <$ Ap x = Ap (a <$ x)

instance Applicative f => Applicative (Ap f) where
  pure x = Ap (pure x)
  Ap f <*> Ap x = Ap (f <*> x)
  Ap x *> Ap y = Ap (x *> y)
  Ap x <* Ap y = Ap (x <* y)
  liftA2 f (Ap x) (Ap y) = Ap (liftA2 f x y)

instance Alternative f => Alternative (Ap f) where
  empty = Ap empty
  Ap x <|> Ap y = Ap (x <|> y)
  some (Ap x) = Ap (some x)
  many (Ap x) = Ap (many x)

instance Monad f => Monad (Ap f) where
  Ap x >>= k = Ap (x >>= \a -> case k a of Ap y -> y)
  Ap x >> Ap y = Ap (x >> y)

instance MonadFail f => MonadFail (Ap f) where
  fail s = Ap (fail s)

instance MonadPlus f => MonadPlus (Ap f) where
  mzero = Ap mzero
  mplus (Ap x) (Ap y) = Ap (mplus x y)

instance Foldable f => Foldable (Ap f) where
  foldMap f (Ap x) = foldMap f x
  foldr f z (Ap x) = foldr f z x
  length (Ap x) = length x
  null (Ap x) = null x

instance Traversable f => Traversable (Ap f) where
  traverse f (Ap x) = fmap Ap (traverse f x)

instance (Applicative f, Semigroup a) => Semigroup (Ap f a) where
  Ap x <> Ap y = Ap (liftA2 (<>) x y)

instance (Applicative f, Monoid a) => Monoid (Ap f a) where
  mempty = Ap (pure mempty)

instance (Applicative f, Bounded a) => Bounded (Ap f a) where
  minBound = Ap (pure minBound)
  maxBound = Ap (pure maxBound)

instance (Applicative f, Num a) => Num (Ap f a) where
  Ap x + Ap y = Ap (liftA2 (+) x y)
  Ap x * Ap y = Ap (liftA2 (*) x y)
  negate (Ap x) = Ap (fmap negate x)
  fromInteger n = Ap (pure (fromInteger n))
  abs (Ap x) = Ap (fmap abs x)
  signum (Ap x) = Ap (fmap signum x)
