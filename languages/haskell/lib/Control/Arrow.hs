-- Control.Arrow (ADR 0069, ADR 0197), from base 4.20.2.0. The instances of Kleisli and ArrowMonad,
-- and those of functions for the classes below Arrow, are not here yet (ADR 0214).
module Control.Arrow
  ( Arrow (..)
  , Kleisli (..)
  , returnA
  , (^>>)
  , (>>^)
  , (>>>)
  , (<<<)
  , (<<^)
  , (^<<)
  , ArrowZero (..)
  , ArrowPlus (..)
  , ArrowChoice (..)
  , ArrowApply (..)
  , ArrowMonad (..)
  , leftApp
  , ArrowLoop (..)
  ) where

import Control.Category
import Prelude hiding (id, (.))

infixr 5 <+>
infixr 3 ***
infixr 3 &&&
infixr 2 +++
infixr 2 |||
infixr 1 ^>>, >>^
infixr 1 ^<<, <<^

class Category a => Arrow a where
  arr :: (b -> c) -> a b c
  first :: a b c -> a (b, d) (c, d)
  second :: a b c -> a (d, b) (d, c)
  (***) :: a b c -> a b' c' -> a (b, b') (c, c')
  (&&&) :: a b c -> a b c' -> a b (c, c')
  first f = f *** id
  second f = id *** f
  f *** g = first f >>> arr swap >>> first g >>> arr swap
    where swap ~(x, y) = (y, x)
  f &&& g = arr (\b -> (b, b)) >>> f *** g

instance Arrow (->) where
  arr f = f
  (f *** g) ~(x, y) = (f x, g y)

newtype Kleisli m a b = Kleisli { runKleisli :: a -> m b }

returnA :: Arrow a => a b b
returnA = id

(^>>) :: Arrow a => (b -> c) -> a c d -> a b d
f ^>> a = arr f >>> a

(>>^) :: Arrow a => a b c -> (c -> d) -> a b d
a >>^ f = a >>> arr f

(<<^) :: Arrow a => a c d -> (b -> c) -> a b d
a <<^ f = a <<< arr f

(^<<) :: Arrow a => (c -> d) -> a b c -> a b d
f ^<< a = arr f <<< a

class Arrow a => ArrowZero a where
  zeroArrow :: a b c

class ArrowZero a => ArrowPlus a where
  (<+>) :: a b c -> a b c -> a b c

class Arrow a => ArrowChoice a where
  left :: a b c -> a (Either b d) (Either c d)
  right :: a b c -> a (Either d b) (Either d c)
  (+++) :: a b c -> a b' c' -> a (Either b b') (Either c c')
  (|||) :: a b d -> a c d -> a (Either b c) d
  left f = f +++ id
  right f = id +++ f
  f +++ g = left f >>> arr mirror >>> left g >>> arr mirror
    where
      mirror :: Either x y -> Either y x
      mirror (Left x) = Right x
      mirror (Right y) = Left y
  f ||| g = f +++ g >>> arr untag
    where
      untag (Left x) = x
      untag (Right y) = y

class Arrow a => ArrowApply a where
  app :: a (a b c, b) c

newtype ArrowMonad a b = ArrowMonad (a () b)

leftApp :: ArrowApply a => a b c -> a (Either b d) (Either c d)
leftApp f = arr choose >>> app
  where
    choose (Left b) = (arr (\() -> b) >>> f >>> arr Left, ())
    choose (Right d) = (arr (\() -> d) >>> arr Right, ())

class Arrow a => ArrowLoop a where
  loop :: a (b, d) (c, d) -> a b c
