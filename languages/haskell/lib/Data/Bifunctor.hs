-- Data.Bifunctor (ADR 0069).
module Data.Bifunctor (Bifunctor (..)) where

import Data.Functor.Const (Const (..))

class Bifunctor p where
  bimap :: (a -> b) -> (c -> d) -> p a c -> p b d
  first :: (a -> b) -> p a c -> p b c
  second :: (b -> c) -> p a b -> p a c
  bimap f g = first f . second g
  first f = bimap f id
  second = bimap id

instance Bifunctor Either where
  bimap f _ (Left a) = Left (f a)
  bimap _ g (Right b) = Right (g b)

instance Bifunctor Const where
  bimap f _ (Const a) = Const (f a)

instance Bifunctor (,) where
  bimap f g (a, b) = (f a, g b)

instance Bifunctor ((,,) x1) where
  bimap f g (y1, a, b) = (y1, f a, g b)

instance Bifunctor ((,,,) x1 x2) where
  bimap f g (y1, y2, a, b) = (y1, y2, f a, g b)

instance Bifunctor ((,,,,) x1 x2 x3) where
  bimap f g (y1, y2, y3, a, b) = (y1, y2, y3, f a, g b)

instance Bifunctor ((,,,,,) x1 x2 x3 x4) where
  bimap f g (y1, y2, y3, y4, a, b) = (y1, y2, y3, y4, f a, g b)

instance Bifunctor ((,,,,,,) x1 x2 x3 x4 x5) where
  bimap f g (y1, y2, y3, y4, y5, a, b) = (y1, y2, y3, y4, y5, f a, g b)
