-- Data.Semigroup (ADR 0069).
module Data.Semigroup
  ( Semigroup ((<>), stimes)
  , stimes
  , All (..)
  , Any (..)
  , Sum (..)
  , Product (..)
  , First (..)
  , Last (..)
  , Endo (..)
  , Dual (..)
  ) where

import Prelude (Semigroup (..), Monoid (..), Eq, Ord, Show, Bool (..), Num (..), Integral, Int, (&&), (||), (.), id, error, otherwise, (==), (<=), quot, rem)

stimes :: (Semigroup a, Integral b) => b -> a -> a
stimes y0 x0
  | y0 <= 0 = error "Data.Semigroup.stimes: positive multiplier expected"
  | otherwise = f x0 y0
  where
    f x y
      | y == 1 = x
      | y `rem` 2 == 0 = f (x <> x) (y `quot` 2)
      | otherwise = x <> f (x <> x) (y `quot` 2)

newtype All = All { getAll :: Bool } deriving (Eq, Ord, Show)
instance Semigroup All where
  All x <> All y = All (x && y)
instance Monoid All where
  mempty = All True

newtype Any = Any { getAny :: Bool } deriving (Eq, Ord, Show)
instance Semigroup Any where
  Any x <> Any y = Any (x || y)
instance Monoid Any where
  mempty = Any False

newtype Sum a = Sum { getSum :: a } deriving (Eq, Ord, Show)
instance Num a => Semigroup (Sum a) where
  Sum x <> Sum y = Sum (x + y)
instance Num a => Monoid (Sum a) where
  mempty = Sum 0

newtype Product a = Product { getProduct :: a } deriving (Eq, Ord, Show)
instance Num a => Semigroup (Product a) where
  Product x <> Product y = Product (x * y)
instance Num a => Monoid (Product a) where
  mempty = Product 1

newtype First a = First { getFirst :: a } deriving (Eq, Ord, Show)
instance Semigroup (First a) where
  a <> _ = a

newtype Last a = Last { getLast :: a } deriving (Eq, Ord, Show)
instance Semigroup (Last a) where
  _ <> b = b

newtype Endo a = Endo { appEndo :: a -> a }
instance Semigroup (Endo a) where
  Endo f <> Endo g = Endo (f . g)
instance Monoid (Endo a) where
  mempty = Endo id

newtype Dual a = Dual { getDual :: a } deriving (Eq, Ord, Show)
instance Semigroup a => Semigroup (Dual a) where
  Dual x <> Dual y = Dual (y <> x)
instance Monoid a => Monoid (Dual a) where
  mempty = Dual mempty
