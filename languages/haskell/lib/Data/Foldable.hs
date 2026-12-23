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
  ) where

import Control.Monad (forM_)
import Data.List (find)
import Prelude hiding (concat, concatMap, and, or, any, all, notElem)
import Control.Applicative (Alternative (..), asum)
import Data.Monoid (All (..), Any (..))

infix 4 `notElem`

traverse_ :: (Foldable t, Applicative f) => (a -> f b) -> t a -> f ()
traverse_ f = foldr (\x acc -> f x *> acc) (pure ())

for_ :: (Foldable t, Applicative f) => t a -> (a -> f b) -> f ()
for_ = flip traverse_

sequenceA_ :: (Foldable t, Applicative f) => t (f a) -> f ()
sequenceA_ = foldr (*>) (pure ())

concat :: Foldable t => t [a] -> [a]
concat = fold

concatMap :: Foldable t => (a -> [b]) -> t a -> [b]
concatMap = foldMap

and :: Foldable t => t Bool -> Bool
and = getAll . foldMap All

or :: Foldable t => t Bool -> Bool
or = getAny . foldMap Any

any :: Foldable t => (a -> Bool) -> t a -> Bool
any p = getAny . foldMap (Any . p)

all :: Foldable t => (a -> Bool) -> t a -> Bool
all p = getAll . foldMap (All . p)

notElem :: (Foldable t, Eq a) => a -> t a -> Bool
notElem x = not . elem x
