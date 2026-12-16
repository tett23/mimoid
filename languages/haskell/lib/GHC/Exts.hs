-- GHC.Exts (ADR 0049, ADR 0069).
module GHC.Exts
  ( Any
  , IsList (..)
  , build
  , augment
  , inline
  ) where

import Unsafe.Coerce (unsafeCoerce)

data Any

class IsList l where
  fromList :: [a] -> l
  fromListN :: Int -> [a] -> l
  toList :: l -> [a]
  fromListN _ = fromList

instance IsList [a] where
  fromList xs = unsafeCoerce xs
  toList xs = unsafeCoerce xs

build :: (forall b. (a -> b -> b) -> b -> b) -> [a]
build g = g (:) []

augment :: (forall b. (a -> b -> b) -> b -> b) -> [a] -> [a]
augment g xs = g (:) xs

inline :: a -> a
inline x = x
