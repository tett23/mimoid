-- Data.Semigroup (ADR 0069).
module Data.Semigroup
  ( Semigroup (..)
  , All (..)
  , Any (..)
  , Sum (..)
  , Product (..)
  , First (..)
  , Last (..)
  , Endo (..)
  , Dual (..)
  ) where

import Prelude (Semigroup (..), NonEmpty (..), Monoid (..), Eq, Ord (..), Ordering (..), Show, Bool (..), Num (..), Integral, (&&), (||), (.), (^), id, error, fromIntegral, otherwise, (==))

stimesIdempotent :: Integral b => b -> a -> a
stimesIdempotent n x
  | n <= 0 = error "stimesIdempotent: positive multiplier expected"
  | otherwise = x

stimesIdempotentMonoid :: (Integral b, Monoid a) => b -> a -> a
stimesIdempotentMonoid n x = case compare n 0 of
  LT -> error "stimesIdempotentMonoid: negative multiplier"
  EQ -> mempty
  GT -> x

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

newtype Product a = Product { getProduct :: a } deriving (Eq, Ord, Show)
instance Num a => Semigroup (Product a) where
  Product x <> Product y = Product (x * y)
  stimes n (Product x) = Product (x ^ n)
instance Num a => Monoid (Product a) where
  mempty = Product 1

newtype First a = First { getFirst :: a } deriving (Eq, Ord, Show)
instance Semigroup (First a) where
  a <> _ = a
  stimes = stimesIdempotent
  sconcat (x :| _) = x

newtype Last a = Last { getLast :: a } deriving (Eq, Ord, Show)
instance Semigroup (Last a) where
  _ <> b = b
  stimes = stimesIdempotent

newtype Endo a = Endo { appEndo :: a -> a }
instance Semigroup (Endo a) where
  Endo f <> Endo g = Endo (f . g)
  stimes n (Endo f)
    | n < 0 = error "stimes (for Endo): negative multiplier"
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
