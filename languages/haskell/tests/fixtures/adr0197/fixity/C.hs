module C (Sub(..), (.*)) where

import D

infixr 5 `outside`

class Sub a where
  infixr 5 .+
  (.+) :: a -> a -> a
  outside :: a -> a -> a

instance Sub Int where
  (.+) = (-)
  outside = (-)
