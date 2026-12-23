-- Non-negative integers of any size with an underflow guard (ADR 0135, ADR 0175).
module Numeric.Natural
  ( Natural
  ) where

import Data.Bits (Bits (..))
import Data.Ix (Ix (..))
import Prelude

-- Never negative.
newtype Natural = Natural Integer

underflow :: a
underflow = error "arithmetic underflow"

toNatural :: Integer -> Natural
toNatural n = if n < 0 then underflow else Natural n

instance Eq Natural where
  (Natural a) == (Natural b) = a == b

instance Ord Natural where
  compare (Natural a) (Natural b) = compare a b
  (Natural a) < (Natural b) = a < b
  (Natural a) <= (Natural b) = a <= b
  (Natural a) > (Natural b) = a > b
  (Natural a) >= (Natural b) = a >= b

instance Show Natural where
  showsPrec d (Natural a) = showsPrec d a

instance Read Natural where
  readsPrec d s = [(Natural n, rest) | (n, rest) <- readsPrec d s, n >= 0]

instance Num Natural where
  (Natural a) + (Natural b) = Natural (a + b)
  (Natural a) - (Natural b) = toNatural (a - b)
  (Natural a) * (Natural b) = Natural (a * b)
  negate (Natural a) = toNatural (negate a)
  abs x = x
  signum (Natural a) = Natural (signum a)
  fromInteger n = toNatural n

instance Enum Natural where
  succ (Natural a) = Natural (a + 1)
  pred (Natural a) = toNatural (a - 1)
  toEnum n = if n < 0 then error "toEnum: unexpected negative Int" else Natural (toInteger n)
  fromEnum (Natural a) =
    if a > 9223372036854775807 then error "fromEnum: out of Int range" else fromInteger a
  enumFrom (Natural a) = map Natural [a ..]
  enumFromThen (Natural a) (Natural b) =
    map Natural (if b >= a then [a, b ..] else [a, b .. 0])
  enumFromTo (Natural a) (Natural b) = map Natural [a .. b]
  enumFromThenTo (Natural a) (Natural b) (Natural c) = map Natural [a, b .. c]

instance Real Natural where
  toRational (Natural a) = toRational a

instance Integral Natural where
  quot (Natural a) (Natural b) = Natural (quot a b)
  rem (Natural a) (Natural b) = Natural (rem a b)
  div (Natural a) (Natural b) = Natural (quot a b)
  mod (Natural a) (Natural b) = Natural (rem a b)
  quotRem (Natural a) (Natural b) =
    let (q, r) = quotRem a b
    in (Natural q, Natural r)
  divMod = quotRem
  toInteger (Natural a) = a

instance Ix Natural where
  range (a, b) = [a .. b]
  index b@(Natural m, _) i@(Natural n)
    | inRange b i = fromInteger (n - m)
    | otherwise = error "Data.Ix.index: Natural out of range"
  inRange (a, b) i = a <= i && i <= b

instance Bits Natural where
  (Natural a) .&. (Natural b) = Natural (a .&. b)
  (Natural a) .|. (Natural b) = Natural (a .|. b)
  xor (Natural a) (Natural b) = Natural (xor a b)
  complement _ = error "Bits.complement: Natural complement undefined"
  shift (Natural a) n = Natural (shift a n)
  shiftL (Natural a) n = Natural (shiftL a n)
  shiftR (Natural a) n = Natural (shiftR a n)
  rotate = shift
  rotateL = shiftL
  rotateR = shiftR
  zeroBits = Natural 0
  bit n = Natural (bit n)
  clearBit x n = x `xor` (bit n .&. x)
  testBit (Natural a) n = testBit a n
  popCount (Natural a) = popCount a
  bitSizeMaybe _ = Nothing
  bitSize _ = error "Data.Bits.bitSize(Natural)"
  isSigned _ = False
