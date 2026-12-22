-- Non-negative integers of any size with an underflow guard (ADR 0135, ADR 0175).
module Numeric.Natural
  ( Natural
  ) where

import Prelude

newtype Natural = Natural Integer

underflow :: a
underflow = error "Arithmetic underflow"

toNatural :: Integer -> Natural
toNatural n = if n < 0 then underflow else Natural n

instance Eq Natural where
  (Natural a) == (Natural b) = a == b

instance Ord Natural where
  compare (Natural a) (Natural b) = compare a b

instance Show Natural where
  showsPrec d (Natural a) = showsPrec d a

instance Read Natural where
  readsPrec d s = [(toNatural n, rest) | (n, rest) <- readsPrec d s, n >= 0]

instance Num Natural where
  (Natural a) + (Natural b) = Natural (a + b)
  (Natural a) - (Natural b) = if a < b then underflow else Natural (a - b)
  (Natural a) * (Natural b) = Natural (a * b)
  negate (Natural a) = if a == 0 then Natural 0 else underflow
  abs x = x
  signum (Natural a) = if a == 0 then Natural 0 else Natural 1
  fromInteger n = toNatural n

instance Enum Natural where
  succ (Natural a) = Natural (a + 1)
  pred (Natural a) = if a <= 0 then underflow else Natural (a - 1)
  toEnum n = toNatural (toInteger n)
  fromEnum (Natural a) = fromEnum a

instance Real Natural where
  toRational (Natural a) = toRational a

instance Integral Natural where
  quot (Natural a) (Natural b) = Natural (quot a b)
  rem (Natural a) (Natural b) = Natural (rem a b)
  div (Natural a) (Natural b) = Natural (div a b)
  mod (Natural a) (Natural b) = Natural (mod a b)
  quotRem (Natural a) (Natural b) =
    let (q, r) = quotRem a b
    in (Natural q, Natural r)
  divMod (Natural a) (Natural b) =
    let (q, r) = divMod a b
    in (Natural q, Natural r)
  toInteger (Natural a) = a
