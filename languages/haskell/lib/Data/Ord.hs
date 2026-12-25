-- Data.Ord (ADR 0069).
module Data.Ord
  ( Ordering (..)
  , Ord (..)
  , comparing
  , clamp
  , Down (..)
  ) where

import Prelude

comparing :: Ord a => (b -> a) -> b -> b -> Ordering
comparing p x y = compare (p x) (p y)

clamp :: Ord a => (a, a) -> a -> a
clamp (low, high) a = min high (max a low)

newtype Down a = Down { getDown :: a }
  deriving Eq

-- As if the type had no field name, like GHC (since base 4.15).
instance Show a => Show (Down a) where
  showsPrec d (Down x) = showParen (d > 10) (showString "Down " . showsPrec 11 x)

instance Read a => Read (Down a) where
  readsPrec d s0 =
    [ (Down x, rest)
    | d <= 10
    , 'D' : 'o' : 'w' : 'n' : c : s1 <- [skipSpaces s0]
    , c `elem` " \t\n\r([\"'"
    , (x, rest) <- readsPrec 11 (skipSpaces (c : s1))
    ]
      ++ [ (x, rest)
         | '(' : s1 <- [skipSpaces s0]
         , (x, s2) <- readsPrec 0 s1
         , ')' : rest <- [skipSpaces s2]
         ]

skipSpaces :: String -> String
skipSpaces = dropWhile (`elem` " \t\n\r")

instance Ord a => Ord (Down a) where
  compare (Down x) (Down y) = compare y x
  Down x < Down y = y < x
  Down x <= Down y = y <= x
  Down x > Down y = y > x
  Down x >= Down y = y >= x
  min (Down x) (Down y) = Down (max y x)
  max (Down x) (Down y) = Down (min y x)

instance Foldable Down where
  foldMap f (Down x) = f x

instance Bounded a => Bounded (Down a) where
  minBound = Down maxBound
  maxBound = Down minBound

-- `fromEnum` and `toEnum` use the complement of a number: -1 - n.
instance (Enum a, Bounded a, Eq a) => Enum (Down a) where
  succ (Down x) = Down (pred x)
  pred (Down x) = Down (succ x)
  fromEnum (Down x) = -1 - fromEnum x
  toEnum n = Down (toEnum (-1 - n))
  enumFrom (Down x)
    | x == minBound = [Down x]
    | otherwise = map Down (enumFromThen x (pred x))
  enumFromThen (Down x) (Down y) = map Down (enumFromThen x y)

instance Semigroup a => Semigroup (Down a) where
  Down x <> Down y = Down (x <> y)
  sconcat (x :| xs) = Down (sconcat (unwrap x :| map unwrap xs))
    where unwrap (Down y) = y
  stimes n (Down x) = Down (stimes n x)

instance Monoid a => Monoid (Down a) where
  mempty = Down mempty
  mconcat xs = Down (mconcat (map unwrap xs))
    where unwrap (Down y) = y

instance Num a => Num (Down a) where
  Down x + Down y = Down (x + y)
  Down x - Down y = Down (x - y)
  Down x * Down y = Down (x * y)
  negate (Down x) = Down (negate x)
  abs (Down x) = Down (abs x)
  signum (Down x) = Down (signum x)
  fromInteger n = Down (fromInteger n)

instance Real a => Real (Down a) where
  toRational (Down x) = toRational x

instance Fractional a => Fractional (Down a) where
  Down x / Down y = Down (x / y)
  recip (Down x) = Down (recip x)
  fromRational r = Down (fromRational r)

instance Floating a => Floating (Down a) where
  pi = Down pi
  Down x ** Down y = Down (x ** y)
  logBase (Down x) (Down y) = Down (logBase x y)
  exp (Down x) = Down (exp x)
  log (Down x) = Down (log x)
  sqrt (Down x) = Down (sqrt x)
  sin (Down x) = Down (sin x)
  cos (Down x) = Down (cos x)
  tan (Down x) = Down (tan x)
  asin (Down x) = Down (asin x)
  acos (Down x) = Down (acos x)
  atan (Down x) = Down (atan x)
  sinh (Down x) = Down (sinh x)
  cosh (Down x) = Down (cosh x)
  tanh (Down x) = Down (tanh x)
  asinh (Down x) = Down (asinh x)
  acosh (Down x) = Down (acosh x)
  atanh (Down x) = Down (atanh x)
  log1p (Down x) = Down (log1p x)
  expm1 (Down x) = Down (expm1 x)
  log1pexp (Down x) = Down (log1pexp x)
  log1mexp (Down x) = Down (log1mexp x)

instance RealFrac a => RealFrac (Down a) where
  properFraction (Down x) = case properFraction x of (n, r) -> (n, Down r)
  truncate (Down x) = truncate x
  round (Down x) = round x
  ceiling (Down x) = ceiling x
  floor (Down x) = floor x

instance RealFloat a => RealFloat (Down a) where
  floatRadix (Down x) = floatRadix x
  floatDigits (Down x) = floatDigits x
  floatRange (Down x) = floatRange x
  decodeFloat (Down x) = decodeFloat x
  encodeFloat m n = Down (encodeFloat m n)
  exponent (Down x) = exponent x
  significand (Down x) = Down (significand x)
  scaleFloat n (Down x) = Down (scaleFloat n x)
  isNaN (Down x) = isNaN x
  isInfinite (Down x) = isInfinite x
  isDenormalized (Down x) = isDenormalized x
  isNegativeZero (Down x) = isNegativeZero x
  isIEEE (Down x) = isIEEE x
  atan2 (Down x) (Down y) = Down (atan2 x y)

instance Functor Down where
  fmap f (Down x) = Down (f x)

instance Applicative Down where
  pure = Down
  Down f <*> Down x = Down (f x)
  liftA2 f (Down x) (Down y) = Down (f x y)

instance Monad Down where
  Down x >>= k = k x

instance Traversable Down where
  traverse f (Down x) = fmap Down (f x)
