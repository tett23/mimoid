-- Data.Functor.Identity (ADR 0069).
module Data.Functor.Identity (Identity (..)) where

import Prelude

newtype Identity a = Identity { runIdentity :: a }

instance Eq a => Eq (Identity a) where
  Identity x == Identity y = x == y
  Identity x /= Identity y = x /= y

instance Ord a => Ord (Identity a) where
  compare (Identity x) (Identity y) = compare x y
  Identity x < Identity y = x < y
  Identity x <= Identity y = x <= y
  Identity x > Identity y = x > y
  Identity x >= Identity y = x >= y
  min (Identity x) (Identity y) = Identity (min x y)
  max (Identity x) (Identity y) = Identity (max x y)

instance Bounded a => Bounded (Identity a) where
  minBound = Identity minBound
  maxBound = Identity maxBound

instance Semigroup a => Semigroup (Identity a) where
  Identity x <> Identity y = Identity (x <> y)
  sconcat (x :| xs) = Identity (sconcat (unwrap x :| map unwrap xs))
    where unwrap (Identity y) = y
  stimes n (Identity x) = Identity (stimes n x)

instance Monoid a => Monoid (Identity a) where
  mempty = Identity mempty
  mconcat xs = Identity (mconcat (map unwrap xs))
    where unwrap (Identity y) = y

instance Enum a => Enum (Identity a) where
  succ (Identity x) = Identity (succ x)
  pred (Identity x) = Identity (pred x)
  toEnum n = Identity (toEnum n)
  fromEnum (Identity x) = fromEnum x
  enumFrom (Identity x) = map Identity (enumFrom x)
  enumFromThen (Identity x) (Identity y) = map Identity (enumFromThen x y)
  enumFromTo (Identity x) (Identity y) = map Identity (enumFromTo x y)
  enumFromThenTo (Identity x) (Identity y) (Identity z) = map Identity (enumFromThenTo x y z)

instance Num a => Num (Identity a) where
  Identity x + Identity y = Identity (x + y)
  Identity x - Identity y = Identity (x - y)
  Identity x * Identity y = Identity (x * y)
  negate (Identity x) = Identity (negate x)
  abs (Identity x) = Identity (abs x)
  signum (Identity x) = Identity (signum x)
  fromInteger n = Identity (fromInteger n)

instance Real a => Real (Identity a) where
  toRational (Identity x) = toRational x

instance Integral a => Integral (Identity a) where
  quot (Identity x) (Identity y) = Identity (quot x y)
  rem (Identity x) (Identity y) = Identity (rem x y)
  div (Identity x) (Identity y) = Identity (div x y)
  mod (Identity x) (Identity y) = Identity (mod x y)
  quotRem (Identity x) (Identity y) = case quotRem x y of (q, r) -> (Identity q, Identity r)
  divMod (Identity x) (Identity y) = case divMod x y of (q, r) -> (Identity q, Identity r)
  toInteger (Identity x) = toInteger x

instance Fractional a => Fractional (Identity a) where
  Identity x / Identity y = Identity (x / y)
  recip (Identity x) = Identity (recip x)
  fromRational r = Identity (fromRational r)

instance Floating a => Floating (Identity a) where
  pi = Identity pi
  Identity x ** Identity y = Identity (x ** y)
  logBase (Identity x) (Identity y) = Identity (logBase x y)
  exp (Identity x) = Identity (exp x)
  log (Identity x) = Identity (log x)
  sqrt (Identity x) = Identity (sqrt x)
  sin (Identity x) = Identity (sin x)
  cos (Identity x) = Identity (cos x)
  tan (Identity x) = Identity (tan x)
  asin (Identity x) = Identity (asin x)
  acos (Identity x) = Identity (acos x)
  atan (Identity x) = Identity (atan x)
  sinh (Identity x) = Identity (sinh x)
  cosh (Identity x) = Identity (cosh x)
  tanh (Identity x) = Identity (tanh x)
  asinh (Identity x) = Identity (asinh x)
  acosh (Identity x) = Identity (acosh x)
  atanh (Identity x) = Identity (atanh x)
  log1p (Identity x) = Identity (log1p x)
  expm1 (Identity x) = Identity (expm1 x)
  log1pexp (Identity x) = Identity (log1pexp x)
  log1mexp (Identity x) = Identity (log1mexp x)

instance RealFrac a => RealFrac (Identity a) where
  properFraction (Identity x) = case properFraction x of (n, r) -> (n, Identity r)
  truncate (Identity x) = truncate x
  round (Identity x) = round x
  ceiling (Identity x) = ceiling x
  floor (Identity x) = floor x

instance RealFloat a => RealFloat (Identity a) where
  floatRadix (Identity x) = floatRadix x
  floatDigits (Identity x) = floatDigits x
  floatRange (Identity x) = floatRange x
  decodeFloat (Identity x) = decodeFloat x
  encodeFloat m n = Identity (encodeFloat m n)
  exponent (Identity x) = exponent x
  significand (Identity x) = Identity (significand x)
  scaleFloat n (Identity x) = Identity (scaleFloat n x)
  isNaN (Identity x) = isNaN x
  isInfinite (Identity x) = isInfinite x
  isDenormalized (Identity x) = isDenormalized x
  isNegativeZero (Identity x) = isNegativeZero x
  isIEEE (Identity x) = isIEEE x
  atan2 (Identity x) (Identity y) = Identity (atan2 x y)

-- As if the type had no field name, like GHC.
instance Show a => Show (Identity a) where
  showsPrec d (Identity x) = showParen (d > 10) (showString "Identity " . showsPrec 11 x)

instance Functor Identity where
  fmap f (Identity x) = Identity (f x)

instance Applicative Identity where
  {-# INLINE pure #-}
  pure = Identity
  Identity f <*> Identity x = Identity (f x)
  liftA2 f (Identity x) (Identity y) = Identity (f x y)

instance Monad Identity where
  {-# INLINE (>>=) #-}
  Identity x >>= f = f x

instance Foldable Identity where
  foldMap f (Identity x) = f x
  foldr f z (Identity x) = f x z
  foldl f z (Identity x) = f z x
  foldr1 _ = runIdentity
  foldl1 _ = runIdentity
  toList (Identity x) = [x]
  null _ = False
  length _ = 1
  elem x (Identity y) = x == y
  maximum = runIdentity
  minimum = runIdentity
  sum = runIdentity
  product = runIdentity

instance Traversable Identity where
  traverse f (Identity x) = fmap Identity (f x)
