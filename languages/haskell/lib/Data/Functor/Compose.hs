-- Data.Functor.Compose (ADR 0197), from base 4.20.2.0.
module Data.Functor.Compose (Compose (..)) where

import Control.Applicative
import Data.Functor.Classes
import Data.Monoid (All (..), Any (..), Product (..), Sum (..))
import GHC.Internal.Read (ReadPrec, readListDefault, readListPrecDefault)
import Prelude

infixr 9 `Compose`

newtype Compose f g a = Compose { getCompose :: f (g a) }

instance Eq (f (g a)) => Eq (Compose f g a) where
  Compose x == Compose y = x == y
  Compose x /= Compose y = x /= y

instance Ord (f (g a)) => Ord (Compose f g a) where
  compare (Compose x) (Compose y) = compare x y
  Compose x < Compose y = x < y
  Compose x <= Compose y = x <= y
  Compose x > Compose y = x > y
  Compose x >= Compose y = x >= y
  min (Compose x) (Compose y) = Compose (min x y)
  max (Compose x) (Compose y) = Compose (max x y)

instance Bounded (f (g a)) => Bounded (Compose f g a) where
  minBound = Compose minBound
  maxBound = Compose maxBound

instance Enum (f (g a)) => Enum (Compose f g a) where
  succ (Compose x) = Compose (succ x)
  pred (Compose x) = Compose (pred x)
  toEnum n = Compose (toEnum n)
  fromEnum (Compose x) = fromEnum x
  enumFrom (Compose x) = map Compose (enumFrom x)
  enumFromThen (Compose x) (Compose y) = map Compose (enumFromThen x y)
  enumFromTo (Compose x) (Compose y) = map Compose (enumFromTo x y)
  enumFromThenTo (Compose x) (Compose y) (Compose z) = map Compose (enumFromThenTo x y z)

instance Semigroup (f (g a)) => Semigroup (Compose f g a) where
  Compose x <> Compose y = Compose (x <> y)
  sconcat (x :| xs) = Compose (sconcat (unwrap x :| map unwrap xs))
    where unwrap (Compose y) = y
  stimes n (Compose x) = Compose (stimes n x)

instance Monoid (f (g a)) => Monoid (Compose f g a) where
  mempty = Compose mempty
  mconcat xs = Compose (mconcat (map unwrap xs))
    where unwrap (Compose y) = y

instance Num (f (g a)) => Num (Compose f g a) where
  Compose x + Compose y = Compose (x + y)
  Compose x - Compose y = Compose (x - y)
  Compose x * Compose y = Compose (x * y)
  negate (Compose x) = Compose (negate x)
  abs (Compose x) = Compose (abs x)
  signum (Compose x) = Compose (signum x)
  fromInteger n = Compose (fromInteger n)

instance Real (f (g a)) => Real (Compose f g a) where
  toRational (Compose x) = toRational x

instance Integral (f (g a)) => Integral (Compose f g a) where
  quot (Compose x) (Compose y) = Compose (quot x y)
  rem (Compose x) (Compose y) = Compose (rem x y)
  div (Compose x) (Compose y) = Compose (div x y)
  mod (Compose x) (Compose y) = Compose (mod x y)
  quotRem (Compose x) (Compose y) = case quotRem x y of (q, r) -> (Compose q, Compose r)
  divMod (Compose x) (Compose y) = case divMod x y of (q, r) -> (Compose q, Compose r)
  toInteger (Compose x) = toInteger x

instance Fractional (f (g a)) => Fractional (Compose f g a) where
  Compose x / Compose y = Compose (x / y)
  recip (Compose x) = Compose (recip x)
  fromRational r = Compose (fromRational r)

instance RealFrac (f (g a)) => RealFrac (Compose f g a) where
  properFraction (Compose x) = case properFraction x of (n, r) -> (n, Compose r)
  truncate (Compose x) = truncate x
  round (Compose x) = round x
  ceiling (Compose x) = ceiling x
  floor (Compose x) = floor x

instance Floating (f (g a)) => Floating (Compose f g a) where
  pi = Compose pi
  Compose x ** Compose y = Compose (x ** y)
  logBase (Compose x) (Compose y) = Compose (logBase x y)
  exp (Compose x) = Compose (exp x)
  log (Compose x) = Compose (log x)
  sqrt (Compose x) = Compose (sqrt x)
  sin (Compose x) = Compose (sin x)
  cos (Compose x) = Compose (cos x)
  tan (Compose x) = Compose (tan x)
  asin (Compose x) = Compose (asin x)
  acos (Compose x) = Compose (acos x)
  atan (Compose x) = Compose (atan x)
  sinh (Compose x) = Compose (sinh x)
  cosh (Compose x) = Compose (cosh x)
  tanh (Compose x) = Compose (tanh x)
  asinh (Compose x) = Compose (asinh x)
  acosh (Compose x) = Compose (acosh x)
  atanh (Compose x) = Compose (atanh x)
  log1p (Compose x) = Compose (log1p x)
  expm1 (Compose x) = Compose (expm1 x)
  log1pexp (Compose x) = Compose (log1pexp x)
  log1mexp (Compose x) = Compose (log1mexp x)

instance RealFloat (f (g a)) => RealFloat (Compose f g a) where
  floatRadix (Compose x) = floatRadix x
  floatDigits (Compose x) = floatDigits x
  floatRange (Compose x) = floatRange x
  decodeFloat (Compose x) = decodeFloat x
  encodeFloat m n = Compose (encodeFloat m n)
  exponent (Compose x) = exponent x
  significand (Compose x) = Compose (significand x)
  scaleFloat n (Compose x) = Compose (scaleFloat n x)
  isNaN (Compose x) = isNaN x
  isInfinite (Compose x) = isInfinite x
  isDenormalized (Compose x) = isDenormalized x
  isNegativeZero (Compose x) = isNegativeZero x
  isIEEE (Compose x) = isIEEE x
  atan2 (Compose x) (Compose y) = Compose (atan2 x y)

instance Show (f (g a)) => Show (Compose f g a) where
  showsPrec d (Compose x) = showsUnaryWith showsPrec "Compose" d x

instance Read (f (g a)) => Read (Compose f g a) where
  readPrec = liftReadPrecCompose readPrec
  readListPrec = readListPrecDefault
  readList = readListDefault

instance (Eq1 f, Eq1 g) => Eq1 (Compose f g) where
    liftEq eq (Compose x) (Compose y) = liftEq (liftEq eq) x y

instance (Ord1 f, Ord1 g) => Ord1 (Compose f g) where
    liftCompare comp (Compose x) (Compose y) =
        liftCompare (liftCompare comp) x y

instance (Read1 f, Read1 g) => Read1 (Compose f g) where
    liftReadPrec rp rl =
        liftReadPrecCompose (liftReadPrec rp' rl')
      where
        rp' = liftReadPrec     rp rl
        rl' = liftReadListPrec rp rl
    liftReadListPrec = liftReadListPrecDefault
    liftReadList     = liftReadListDefault

liftReadPrecCompose :: ReadPrec (f (g a)) -> ReadPrec (Compose f g a)
liftReadPrecCompose rp = readData (readUnaryWith rp "Compose" Compose)

instance (Show1 f, Show1 g) => Show1 (Compose f g) where
    liftShowsPrec sp sl =
        liftShowsPrecCompose (liftShowsPrec sp' sl')
      where
        sp' = liftShowsPrec sp sl
        sl' = liftShowList sp sl

liftShowsPrecCompose :: (Int -> f (g a) -> ShowS) -> Int -> Compose f g a -> ShowS
liftShowsPrecCompose sp d (Compose x) = showsUnaryWith sp "Compose" d x

instance (Functor f, Functor g) => Functor (Compose f g) where
    fmap f (Compose x) = Compose (fmap (fmap f) x)
    a <$ (Compose x) = Compose (fmap (a <$) x)

instance (Foldable f, Foldable g) => Foldable (Compose f g) where
    fold (Compose t) = foldMap fold t
    foldMap f (Compose t) = foldMap (foldMap f) t
    foldMap' f (Compose t) = foldMap' (foldMap' f) t
    foldr f b (Compose fga) = foldr (\ga acc -> foldr f acc ga) b fga
    foldr' f b (Compose fga) = foldr' (\ga acc -> foldr' f acc ga) b fga
    foldl f b (Compose fga) = foldl (\acc ga -> foldl f acc ga) b fga
    foldl' f b (Compose fga) = foldl' (\acc ga -> foldl' f acc ga) b fga
    null (Compose t) = null t || getAll (foldMap (All . null) t)
    length (Compose t) = getSum (foldMap' (Sum . length) t)
    elem x (Compose t) = getAny (foldMap (Any . elem x) t)
    minimum (Compose fga) = minimum $ map minimum $ filter (not . null) $ toList fga
    maximum (Compose fga) = maximum $ map maximum $ filter (not . null) $ toList fga
    sum (Compose t) = getSum (foldMap' (Sum . sum) t)
    product (Compose t) = getProduct (foldMap' (Product . product) t)

instance (Traversable f, Traversable g) => Traversable (Compose f g) where
    traverse f (Compose t) = Compose <$> traverse (traverse f) t

instance (Applicative f, Applicative g) => Applicative (Compose f g) where
    pure x = Compose (pure (pure x))
    Compose f <*> Compose x = Compose (liftA2 (<*>) f x)
    liftA2 f (Compose x) (Compose y) =
      Compose (liftA2 (liftA2 f) x y)

instance (Alternative f, Applicative g) => Alternative (Compose f g) where
    empty = Compose empty
    Compose x <|> Compose y = Compose (x <|> y)
    some (Compose x) = Compose (fmap sequenceA (some x))
    many (Compose x) = Compose (fmap sequenceA (many x))
