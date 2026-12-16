-- Data.Tuple (ADR 0069).
module Data.Tuple
  ( fst
  , snd
  , curry
  , uncurry
  , swap
  ) where

import Prelude (fst, snd, curry, uncurry)

swap :: (a, b) -> (b, a)
swap (a, b) = (b, a)
