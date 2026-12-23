-- Data.Traversable (ADR 0069).
module Data.Traversable
  ( Traversable (..)
  , for
  , forM
  , mapM
  , sequence
  , mapAccumL
  ) where

import Data.List (mapAccumL)
import Prelude (Traversable (..), Applicative, Monad, flip)

for :: (Traversable t, Applicative f) => t a -> (a -> f b) -> f (t b)
for = flip traverse

forM :: (Traversable t, Monad m) => t a -> (a -> m b) -> m (t b)
forM = flip mapM
