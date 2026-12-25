-- Data.Functor.Contravariant (ADR 0201), from base 4.20.2.0. The instances for Sum,
-- Product and Compose are in GHC.Internal.Contravariant.
module Data.Functor.Contravariant
  ( Contravariant (..)
  , phantom
  , (>$<)
  , (>$$<)
  , ($<)
  , Predicate (..)
  , Comparison (..)
  , defaultComparison
  , Equivalence (..)
  , defaultEquivalence
  , comparisonEquivalence
  , Op (..)
  ) where

import Control.Applicative (Const (..))
import qualified Control.Category as C
import Data.Function (on)
import Data.Monoid (All (..), Alt (..))
import Data.Proxy (Proxy (..))
import Data.Semigroup (Semigroup (..))
import Prelude

class Contravariant f where
  contramap :: (a' -> a) -> f a -> f a'
  (>$) :: b -> f b -> f a
  (>$) = contramap . const

infixl 4 >$, $<, >$<, >$$<

phantom :: (Functor f, Contravariant f) => f a -> f b
phantom x = () <$ x $< ()

($<) :: Contravariant f => f b -> b -> f a
($<) = flip (>$)

(>$<) :: Contravariant f => (a -> b) -> f b -> f a
(>$<) = contramap

(>$$<) :: Contravariant f => f b -> (a -> b) -> f a
(>$$<) = flip contramap

instance Contravariant (Const a) where
  contramap _ (Const a) = Const a

instance Contravariant Proxy where
  contramap _ _ = Proxy

instance Contravariant f => Contravariant (Alt f) where
  contramap f (Alt a) = Alt (contramap f a)

newtype Predicate a = Predicate { getPredicate :: a -> Bool }

instance Semigroup (Predicate a) where
  Predicate p <> Predicate q = Predicate (\a -> p a && q a)
  stimes n (Predicate p) = Predicate (\a -> getAll (stimes n (All (p a))))

instance Monoid (Predicate a) where
  mempty = Predicate (\_ -> True)

instance Contravariant Predicate where
  contramap f (Predicate p) = Predicate (p . f)

newtype Comparison a = Comparison { getComparison :: a -> a -> Ordering }

instance Semigroup (Comparison a) where
  Comparison p <> Comparison q = Comparison (\a b -> p a b <> q a b)
  stimes n (Comparison p) = Comparison (\a b -> stimes n (p a b))

instance Monoid (Comparison a) where
  mempty = Comparison (\_ _ -> EQ)

instance Contravariant Comparison where
  contramap f (Comparison g) = Comparison (on g f)

defaultComparison :: Ord a => Comparison a
defaultComparison = Comparison compare

newtype Equivalence a = Equivalence { getEquivalence :: a -> a -> Bool }

instance Semigroup (Equivalence a) where
  Equivalence p <> Equivalence q = Equivalence (\a b -> p a b && q a b)
  stimes n (Equivalence p) = Equivalence (\a b -> getAll (stimes n (All (p a b))))

instance Monoid (Equivalence a) where
  mempty = Equivalence (\_ _ -> True)

instance Contravariant Equivalence where
  contramap f (Equivalence g) = Equivalence (on g f)

defaultEquivalence :: Eq a => Equivalence a
defaultEquivalence = Equivalence (==)

comparisonEquivalence :: Comparison a -> Equivalence a
comparisonEquivalence (Comparison p) = Equivalence (\a b -> p a b == EQ)

newtype Op a b = Op { getOp :: b -> a }

instance Semigroup a => Semigroup (Op a b) where
  Op f <> Op g = Op (\b -> f b <> g b)
  stimes n (Op f) = Op (\b -> stimes n (f b))

instance Monoid a => Monoid (Op a b) where
  mempty = Op (\_ -> mempty)

instance C.Category Op where
  id = Op id
  Op f . Op g = Op (g . f)

instance Contravariant (Op a) where
  contramap f (Op g) = Op (g . f)

instance Num a => Num (Op a b) where
  Op f + Op g = Op (\a -> f a + g a)
  Op f * Op g = Op (\a -> f a * g a)
  Op f - Op g = Op (\a -> f a - g a)
  abs (Op f) = Op (abs . f)
  signum (Op f) = Op (signum . f)
  fromInteger = Op . const . fromInteger

instance Fractional a => Fractional (Op a b) where
  Op f / Op g = Op (\a -> f a / g a)
  recip (Op f) = Op (recip . f)
  fromRational = Op . const . fromRational

instance Floating a => Floating (Op a b) where
  pi = Op (const pi)
  exp (Op f) = Op (exp . f)
  sqrt (Op f) = Op (sqrt . f)
  log (Op f) = Op (log . f)
  sin (Op f) = Op (sin . f)
  tan (Op f) = Op (tan . f)
  cos (Op f) = Op (cos . f)
  asin (Op f) = Op (asin . f)
  atan (Op f) = Op (atan . f)
  acos (Op f) = Op (acos . f)
  sinh (Op f) = Op (sinh . f)
  tanh (Op f) = Op (tanh . f)
  cosh (Op f) = Op (cosh . f)
  asinh (Op f) = Op (asinh . f)
  atanh (Op f) = Op (atanh . f)
  acosh (Op f) = Op (acosh . f)
  Op f ** Op g = Op (\a -> f a ** g a)
  logBase (Op f) (Op g) = Op (\a -> logBase (f a) (g a))
