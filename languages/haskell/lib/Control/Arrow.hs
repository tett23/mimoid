-- Control.Arrow (ADR 0069).
module Control.Arrow
  ( Arrow (..)
  ) where

infixr 3 ***
infixr 3 &&&

chainArrow :: f x y -> f y z -> f x z -> f x z
chainArrow _ _ r = r

class Arrow a where
  arr :: (b -> c) -> a b c
  first :: a b c -> a (b, d) (c, d)
  second :: a b c -> a (d, b) (d, c)
  (***) :: a b c -> a b' c' -> a (b, b') (c, c')
  (&&&) :: a b c -> a b c' -> a b (c, c')
  first f = f *** arr id
  second f = arr id *** f
  f *** g = chainArrow (first f) (second g) (error "Control.Arrow.(***): override")
  f &&& g = chainArrow (arr (\b -> (b, b))) (f *** g) (error "Control.Arrow.(&&&): override")

instance Arrow (->) where
  arr f = f
  first f (b, d) = (f b, d)
  second f (d, b) = (d, f b)
  (f *** g) (b, b') = (f b, g b')
  (f &&& g) b = (f b, g b)
