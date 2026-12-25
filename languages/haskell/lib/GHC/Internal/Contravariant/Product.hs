-- The instance of Contravariant for Data.Functor.Product (ADR 0201), from base 4.20.2.0. A program
-- loads this module only when it uses both.
module GHC.Internal.Contravariant.Product () where

import Data.Functor.Contravariant (Contravariant (..))
import Data.Functor.Product (Product (..))

instance (Contravariant f, Contravariant g) => Contravariant (Product f g) where
  contramap f (Pair a b) = Pair (contramap f a) (contramap f b)
