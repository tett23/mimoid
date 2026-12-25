-- The types and functions that Data.Monoid and Data.Semigroup share (ADR 0069, ADR 0197).
module GHC.Internal.Data.Semigroup.Internal
  ( All (..)
  , Any (..)
  , Sum (..)
  , Product (..)
  , Endo (..)
  , Dual (..)
  , Alt (..)
  , stimesIdempotent
  , stimesIdempotentMonoid
  , stimesMonoid
  ) where

import Control.Applicative (Alternative (..))
import Control.Monad (MonadPlus (..))
import Prelude

stimesIdempotent :: Integral b => b -> a -> a
stimesIdempotent n x
  | n <= 0 = errorWithoutStackTrace "stimesIdempotent: positive multiplier expected"
  | otherwise = x

stimesIdempotentMonoid :: (Integral b, Monoid a) => b -> a -> a
stimesIdempotentMonoid n x = case compare n 0 of
  LT -> errorWithoutStackTrace "stimesIdempotentMonoid: negative multiplier"
  EQ -> mempty
  GT -> x

stimesMonoid :: (Integral b, Monoid a) => b -> a -> a
stimesMonoid n x0 = case compare n 0 of
  LT -> errorWithoutStackTrace "stimesMonoid: negative multiplier"
  EQ -> mempty
  GT -> f x0 n
  where
    f x y
      | even y = f (x <> x) (y `quot` 2)
      | y == 1 = x
      | otherwise = g (x <> x) (y `quot` 2) x
    g x y z
      | even y = g (x <> x) (y `quot` 2) z
      | y == 1 = x <> z
      | otherwise = g (x <> x) (y `quot` 2) (x <> z)

newtype All = All { getAll :: Bool } deriving (Eq, Ord, Show)
instance Semigroup All where
  All x <> All y = All (x && y)
  stimes = stimesIdempotentMonoid
instance Monoid All where
  mempty = All True

newtype Any = Any { getAny :: Bool } deriving (Eq, Ord, Show)
instance Semigroup Any where
  Any x <> Any y = Any (x || y)
  stimes = stimesIdempotentMonoid
instance Monoid Any where
  mempty = Any False

newtype Sum a = Sum { getSum :: a } deriving (Eq, Ord, Show)
instance Num a => Semigroup (Sum a) where
  Sum x <> Sum y = Sum (x + y)
  stimes n (Sum x) = Sum (fromIntegral n * x)
instance Num a => Monoid (Sum a) where
  mempty = Sum 0
  mconcat = foldl' (<>) mempty

newtype Product a = Product { getProduct :: a } deriving (Eq, Ord, Show)
instance Num a => Semigroup (Product a) where
  Product x <> Product y = Product (x * y)
  stimes n (Product x) = Product (x ^ n)
instance Num a => Monoid (Product a) where
  mempty = Product 1
  mconcat = foldl' (<>) mempty

newtype Endo a = Endo { appEndo :: a -> a }
instance Semigroup (Endo a) where
  Endo f <> Endo g = Endo (f . g)
  stimes n (Endo f)
    | n < 0 = errorWithoutStackTrace "stimes (for Endo): negative multiplier"
    | otherwise = Endo (go n)
    where
      go i x = if i == 0 then x else f (go (i - 1) x)
instance Monoid (Endo a) where
  mempty = Endo id

newtype Dual a = Dual { getDual :: a } deriving (Eq, Ord, Show)
instance Semigroup a => Semigroup (Dual a) where
  Dual x <> Dual y = Dual (y <> x)
  stimes n (Dual x) = Dual (stimes n x)
instance Monoid a => Monoid (Dual a) where
  mempty = Dual mempty

instance Foldable Sum where
  foldMap f (Sum x) = f x
  foldr f z (Sum x) = f x z
  foldl f z (Sum x) = f z x
  foldr1 _ = getSum
  foldl1 _ = getSum
  toList (Sum x) = [x]
  null _ = False
  length _ = 1
  elem x (Sum y) = x == y
  maximum = getSum
  minimum = getSum
  sum = getSum
  product = getSum

instance Foldable Product where
  foldMap f (Product x) = f x
  foldr f z (Product x) = f x z
  foldl f z (Product x) = f z x
  foldr1 _ = getProduct
  foldl1 _ = getProduct
  toList (Product x) = [x]
  null _ = False
  length _ = 1
  elem x (Product y) = x == y
  maximum = getProduct
  minimum = getProduct
  sum = getProduct
  product = getProduct

instance Foldable Dual where
  foldMap f (Dual x) = f x
  foldr f z (Dual x) = f x z
  foldl f z (Dual x) = f z x
  foldr1 _ = getDual
  foldl1 _ = getDual
  toList (Dual x) = [x]
  null _ = False
  length _ = 1
  elem x (Dual y) = x == y
  maximum = getDual
  minimum = getDual
  sum = getDual
  product = getDual

instance Bounded All where
  minBound = All False
  maxBound = All True

instance Bounded Any where
  minBound = Any False
  maxBound = Any True

instance Bounded a => Bounded (Sum a) where
  minBound = Sum minBound
  maxBound = Sum maxBound

instance Num a => Num (Sum a) where
  Sum x + Sum y = Sum (x + y)
  Sum x - Sum y = Sum (x - y)
  Sum x * Sum y = Sum (x * y)
  negate (Sum x) = Sum (negate x)
  abs (Sum x) = Sum (abs x)
  signum (Sum x) = Sum (signum x)
  fromInteger n = Sum (fromInteger n)

instance Functor Sum where
  fmap f (Sum x) = Sum (f x)

instance Applicative Sum where
  pure = Sum
  Sum f <*> Sum x = Sum (f x)
  liftA2 f (Sum x) (Sum y) = Sum (f x y)

instance Monad Sum where
  Sum x >>= k = k x

instance Traversable Sum where
  traverse f (Sum x) = fmap Sum (f x)

instance Bounded a => Bounded (Product a) where
  minBound = Product minBound
  maxBound = Product maxBound

instance Num a => Num (Product a) where
  Product x + Product y = Product (x + y)
  Product x - Product y = Product (x - y)
  Product x * Product y = Product (x * y)
  negate (Product x) = Product (negate x)
  abs (Product x) = Product (abs x)
  signum (Product x) = Product (signum x)
  fromInteger n = Product (fromInteger n)

instance Functor Product where
  fmap f (Product x) = Product (f x)

instance Applicative Product where
  pure = Product
  Product f <*> Product x = Product (f x)
  liftA2 f (Product x) (Product y) = Product (f x y)

instance Monad Product where
  Product x >>= k = k x

instance Traversable Product where
  traverse f (Product x) = fmap Product (f x)

instance Bounded a => Bounded (Dual a) where
  minBound = Dual minBound
  maxBound = Dual maxBound

instance Functor Dual where
  fmap f (Dual x) = Dual (f x)

instance Applicative Dual where
  pure = Dual
  Dual f <*> Dual x = Dual (f x)
  liftA2 f (Dual x) (Dual y) = Dual (f x y)

instance Monad Dual where
  Dual x >>= k = k x

instance Traversable Dual where
  traverse f (Dual x) = fmap Dual (f x)

newtype Alt f a = Alt { getAlt :: f a }

instance Eq (f a) => Eq (Alt f a) where
  Alt x == Alt y = x == y
  Alt x /= Alt y = x /= y

instance Ord (f a) => Ord (Alt f a) where
  compare (Alt x) (Alt y) = compare x y
  Alt x < Alt y = x < y
  Alt x <= Alt y = x <= y
  Alt x > Alt y = x > y
  Alt x >= Alt y = x >= y
  min (Alt x) (Alt y) = Alt (min x y)
  max (Alt x) (Alt y) = Alt (max x y)

instance Num (f a) => Num (Alt f a) where
  Alt x + Alt y = Alt (x + y)
  Alt x - Alt y = Alt (x - y)
  Alt x * Alt y = Alt (x * y)
  negate (Alt x) = Alt (negate x)
  abs (Alt x) = Alt (abs x)
  signum (Alt x) = Alt (signum x)
  fromInteger n = Alt (fromInteger n)

instance Enum (f a) => Enum (Alt f a) where
  succ (Alt x) = Alt (succ x)
  pred (Alt x) = Alt (pred x)
  toEnum n = Alt (toEnum n)
  fromEnum (Alt x) = fromEnum x
  enumFrom (Alt x) = map Alt (enumFrom x)
  enumFromThen (Alt x) (Alt y) = map Alt (enumFromThen x y)
  enumFromTo (Alt x) (Alt y) = map Alt (enumFromTo x y)
  enumFromThenTo (Alt x) (Alt y) (Alt z) = map Alt (enumFromThenTo x y z)

instance Show (f a) => Show (Alt f a) where
  showsPrec d (Alt x) =
    showParen (d > 10) (showString "Alt {getAlt = " . showsPrec 0 x . showString "}")

instance Functor f => Functor (Alt f) where
  fmap f (Alt x) = Alt (fmap f x)
  a <$ Alt x = Alt (a <$ x)

instance Applicative f => Applicative (Alt f) where
  pure x = Alt (pure x)
  Alt f <*> Alt x = Alt (f <*> x)
  Alt x *> Alt y = Alt (x *> y)
  Alt x <* Alt y = Alt (x <* y)
  liftA2 f (Alt x) (Alt y) = Alt (liftA2 f x y)

instance Alternative f => Alternative (Alt f) where
  empty = Alt empty
  Alt x <|> Alt y = Alt (x <|> y)
  some (Alt x) = Alt (some x)
  many (Alt x) = Alt (many x)

instance Monad f => Monad (Alt f) where
  Alt x >>= k = Alt (x >>= \a -> case k a of Alt y -> y)
  Alt x >> Alt y = Alt (x >> y)

instance MonadPlus f => MonadPlus (Alt f) where
  mzero = Alt mzero
  mplus (Alt x) (Alt y) = Alt (mplus x y)

instance Foldable f => Foldable (Alt f) where
  foldMap f (Alt x) = foldMap f x
  foldr f z (Alt x) = foldr f z x
  length (Alt x) = length x
  null (Alt x) = null x

instance Traversable f => Traversable (Alt f) where
  traverse f (Alt x) = fmap Alt (traverse f x)

instance Alternative f => Semigroup (Alt f a) where
  Alt x <> Alt y = Alt (x <|> y)
  stimes = stimesMonoid

instance Alternative f => Monoid (Alt f a) where
  mempty = Alt empty
