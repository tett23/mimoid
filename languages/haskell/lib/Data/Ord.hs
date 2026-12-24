-- Data.Ord (ADR 0069).
module Data.Ord
  ( Ordering (..)
  , Ord (..)
  , comparing
  , Down (..)
  ) where

import Prelude (Ordering (..), Ord (..), Eq (..), Show (..), Bounded (..), Read (..), Foldable (..))

comparing :: Ord a => (b -> a) -> b -> b -> Ordering
comparing p x y = compare (p x) (p y)

newtype Down a = Down { getDown :: a }
  deriving (Eq, Show)

instance Ord a => Ord (Down a) where
  compare (Down x) (Down y) = compare y x
  Down x < Down y = y < x
  Down x <= Down y = y <= x
  Down x > Down y = y > x
  Down x >= Down y = y >= x
  min (Down x) (Down y) = Down (max y x)
  max (Down x) (Down y) = Down (min y x)

instance Foldable Down where
  foldMap f (Down x) = f x

instance Bounded a => Bounded (Down a) where
  minBound = Down maxBound
  maxBound = Down minBound
