-- The instance of Contravariant for Data.Functor.Sum (ADR 0201), from base 4.20.2.0. A program
-- loads this module only when it uses both.
module GHC.Internal.Contravariant.Sum () where

import Data.Functor.Contravariant (Contravariant (..))
import Data.Functor.Sum (Sum (..))

instance (Contravariant f, Contravariant g) => Contravariant (Sum f g) where
  contramap f (InL xs) = InL (contramap f xs)
  contramap f (InR ys) = InR (contramap f ys)
