-- Data.Functor.Const (ADR 0197), after ghc-internal 9.1003.0.
module Data.Functor.Const (Const (..)) where

import Prelude

newtype Const a b = Const { getConst :: a }

instance Eq a => Eq (Const a b) where
  Const x == Const y = x == y
  Const x /= Const y = x /= y

instance Ord a => Ord (Const a b) where
  compare (Const x) (Const y) = compare x y
  Const x < Const y = x < y
  Const x <= Const y = x <= y
  Const x > Const y = x > y
  Const x >= Const y = x >= y
  min (Const x) (Const y) = Const (min x y)
  max (Const x) (Const y) = Const (max x y)

instance Bounded a => Bounded (Const a b) where
  minBound = Const minBound
  maxBound = Const maxBound

instance Semigroup a => Semigroup (Const a b) where
  Const x <> Const y = Const (x <> y)
  sconcat (x :| xs) = Const (sconcat (unwrap x :| map unwrap xs))
    where unwrap (Const y) = y
  stimes n (Const x) = Const (stimes n x)

instance Monoid a => Monoid (Const a b) where
  mempty = Const mempty
  mconcat xs = Const (mconcat (map unwrap xs))
    where unwrap (Const y) = y

instance Enum a => Enum (Const a b) where
  succ (Const x) = Const (succ x)
  pred (Const x) = Const (pred x)
  toEnum n = Const (toEnum n)
  fromEnum (Const x) = fromEnum x
  enumFrom (Const x) = map Const (enumFrom x)
  enumFromThen (Const x) (Const y) = map Const (enumFromThen x y)
  enumFromTo (Const x) (Const y) = map Const (enumFromTo x y)
  enumFromThenTo (Const x) (Const y) (Const z) = map Const (enumFromThenTo x y z)

instance Num a => Num (Const a b) where
  Const x + Const y = Const (x + y)
  Const x - Const y = Const (x - y)
  Const x * Const y = Const (x * y)
  negate (Const x) = Const (negate x)
  abs (Const x) = Const (abs x)
  signum (Const x) = Const (signum x)
  fromInteger n = Const (fromInteger n)

instance Real a => Real (Const a b) where
  toRational (Const x) = toRational x

instance Integral a => Integral (Const a b) where
  quot (Const x) (Const y) = Const (quot x y)
  rem (Const x) (Const y) = Const (rem x y)
  div (Const x) (Const y) = Const (div x y)
  mod (Const x) (Const y) = Const (mod x y)
  quotRem (Const x) (Const y) = case quotRem x y of (q, r) -> (Const q, Const r)
  divMod (Const x) (Const y) = case divMod x y of (q, r) -> (Const q, Const r)
  toInteger (Const x) = toInteger x

instance Fractional a => Fractional (Const a b) where
  Const x / Const y = Const (x / y)
  recip (Const x) = Const (recip x)
  fromRational r = Const (fromRational r)

instance Floating a => Floating (Const a b) where
  pi = Const pi
  Const x ** Const y = Const (x ** y)
  logBase (Const x) (Const y) = Const (logBase x y)
  exp (Const x) = Const (exp x)
  log (Const x) = Const (log x)
  sqrt (Const x) = Const (sqrt x)
  sin (Const x) = Const (sin x)
  cos (Const x) = Const (cos x)
  tan (Const x) = Const (tan x)
  asin (Const x) = Const (asin x)
  acos (Const x) = Const (acos x)
  atan (Const x) = Const (atan x)
  sinh (Const x) = Const (sinh x)
  cosh (Const x) = Const (cosh x)
  tanh (Const x) = Const (tanh x)
  asinh (Const x) = Const (asinh x)
  acosh (Const x) = Const (acosh x)
  atanh (Const x) = Const (atanh x)
  log1p (Const x) = Const (log1p x)
  expm1 (Const x) = Const (expm1 x)
  log1pexp (Const x) = Const (log1pexp x)
  log1mexp (Const x) = Const (log1mexp x)

instance RealFrac a => RealFrac (Const a b) where
  properFraction (Const x) = case properFraction x of (n, r) -> (n, Const r)
  truncate (Const x) = truncate x
  round (Const x) = round x
  ceiling (Const x) = ceiling x
  floor (Const x) = floor x

instance RealFloat a => RealFloat (Const a b) where
  floatRadix (Const x) = floatRadix x
  floatDigits (Const x) = floatDigits x
  floatRange (Const x) = floatRange x
  decodeFloat (Const x) = decodeFloat x
  encodeFloat m n = Const (encodeFloat m n)
  exponent (Const x) = exponent x
  significand (Const x) = Const (significand x)
  scaleFloat n (Const x) = Const (scaleFloat n x)
  isNaN (Const x) = isNaN x
  isInfinite (Const x) = isInfinite x
  isDenormalized (Const x) = isDenormalized x
  isNegativeZero (Const x) = isNegativeZero x
  isIEEE (Const x) = isIEEE x
  atan2 (Const x) (Const y) = Const (atan2 x y)

-- As if the type had no field name, like GHC.
instance Show a => Show (Const a b) where
  showsPrec d (Const x) = showParen (d > 10) (showString "Const " . showsPrec 11 x)

instance Foldable (Const m) where
  foldMap _ _ = mempty

instance Functor (Const m) where
  fmap _ (Const v) = Const v

instance Traversable (Const m) where
  traverse _ (Const m) = pure (Const m)

instance Monoid m => Applicative (Const m) where
  pure _ = Const mempty
  liftA2 _ (Const x) (Const y) = Const (x <> y)
  Const f <*> Const v = Const (f <> v)
