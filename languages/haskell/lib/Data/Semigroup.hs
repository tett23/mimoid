-- Data.Semigroup (ADR 0069).
module Data.Semigroup
  ( Semigroup (..)
  , NonEmpty (..)
  , All (..)
  , Any (..)
  , Sum (..)
  , Product (..)
  , First (..)
  , Last (..)
  , Endo (..)
  , Dual (..)
  ) where

import Prelude (Semigroup (..), NonEmpty (..), Monoid (..), Foldable (..), Eq, Ord (..), Ordering (..), Show, Bool (..), Num (..), Integral, (&&), (||), (.), (^), id, error, fromIntegral, otherwise, (==))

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

instance Foldable First where
  foldMap f (First x) = f x

instance Foldable Last where
  foldMap f (Last x) = f x
