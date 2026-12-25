-- Data.Bool (ADR 0197).
module Data.Bool
  ( Bool (..)
  , (&&)
  , (||)
  , not
  , otherwise
  , bool
  ) where

import Prelude

-- The second value is the one for True.
bool :: a -> a -> Bool -> a
bool f _ False = f
bool _ t True = t
