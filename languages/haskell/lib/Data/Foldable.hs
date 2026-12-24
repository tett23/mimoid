-- Data.Foldable (ADR 0069).
module Data.Foldable
  ( Foldable (..)
  , traverse_
  , for_
  , sequenceA_
  , asum
  , concat
  , concatMap
  , and
  , or
  , any
  , all
  , notElem
  , find
  , forM_
  , mapM_
  , sequence_
  , msum
  ) where

import Control.Monad (forM_, msum)
import Data.List (find)
import Prelude
import Control.Applicative (asum)

traverse_ :: (Foldable t, Applicative f) => (a -> f b) -> t a -> f ()
traverse_ f = foldr (\x acc -> f x *> acc) (pure ())

for_ :: (Foldable t, Applicative f) => t a -> (a -> f b) -> f ()
for_ = flip traverse_

sequenceA_ :: (Foldable t, Applicative f) => t (f a) -> f ()
sequenceA_ = foldr (*>) (pure ())
