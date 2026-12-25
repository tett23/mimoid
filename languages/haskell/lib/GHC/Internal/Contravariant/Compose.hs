-- The instance of Contravariant for Data.Functor.Compose (ADR 0201), from base 4.20.2.0. A program
-- loads this module only when it uses both.
module GHC.Internal.Contravariant.Compose () where

import Data.Functor.Compose (Compose (..))
import Data.Functor.Contravariant (Contravariant (..))

instance (Functor f, Contravariant g) => Contravariant (Compose f g) where
  contramap f (Compose fga) = Compose (fmap (contramap f) fga)
