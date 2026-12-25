{-# LANGUAGE AllowAmbiguousTypes #-}
-- GHC.TypeLits: the strings and the numbers in types (ADR 0183, ADR 0253).
module GHC.TypeLits
  ( Symbol
  , Nat
  , Natural
  , KnownSymbol (symbolSing)
  , KnownNat (natSing)
  , KnownChar (charSing)
  , SSymbol
  , SNat
  , SChar
  , symbolVal
  , natVal
  , charVal
  , fromSSymbol
  , fromSNat
  , fromSChar
  ) where

import Numeric.Natural (Natural)

data Symbol

type Nat = Natural

newtype SSymbol s = UnsafeSSymbol String

newtype SNat n = UnsafeSNat Natural

newtype SChar c = UnsafeSChar Char

-- The compiler makes the dictionaries for the strings and the numbers in types.
class KnownSymbol s where
  symbolSing :: SSymbol s

class KnownNat n where
  natSing :: SNat n

class KnownChar c where
  charSing :: SChar c

symbolVal :: forall s proxy. KnownSymbol s => proxy s -> String
symbolVal _ = fromSSymbol (symbolSing @s)

natVal :: forall n proxy. KnownNat n => proxy n -> Integer
natVal _ = fromSNat (natSing @n)

charVal :: forall c proxy. KnownChar c => proxy c -> Char
charVal _ = fromSChar (charSing @c)

fromSSymbol :: SSymbol s -> String
fromSSymbol (UnsafeSSymbol s) = s

fromSNat :: SNat n -> Integer
fromSNat (UnsafeSNat n) = toInteger n

fromSChar :: SChar c -> Char
fromSChar (UnsafeSChar c) = c
