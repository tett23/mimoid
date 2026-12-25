{-# LANGUAGE PatternSynonyms #-}
-- Data.Tuple (ADR 0069, ADR 0197).
module Data.Tuple
  ( Solo (MkSolo, Solo)
  , getSolo
  , fst
  , snd
  , curry
  , uncurry
  , swap
  ) where

import Prelude

swap :: (a, b) -> (b, a)
swap (a, b) = (b, a)

data Solo a = MkSolo a deriving (Eq, Ord, Show)

pattern Solo :: a -> Solo a
pattern Solo x = MkSolo x

{-# COMPLETE Solo #-}

getSolo :: Solo a -> a
getSolo (MkSolo a) = a

instance Bounded a => Bounded (Solo a) where
  minBound = MkSolo minBound
  maxBound = MkSolo maxBound

instance Enum a => Enum (Solo a) where
  succ (MkSolo x) = MkSolo (succ x)
  pred (MkSolo x) = MkSolo (pred x)
  toEnum n = MkSolo (toEnum n)
  fromEnum (MkSolo x) = fromEnum x
  enumFrom (MkSolo x) = map MkSolo (enumFrom x)
  enumFromThen (MkSolo x) (MkSolo y) = map MkSolo (enumFromThen x y)
  enumFromTo (MkSolo x) (MkSolo y) = map MkSolo (enumFromTo x y)
  enumFromThenTo (MkSolo x) (MkSolo y) (MkSolo z) = map MkSolo (enumFromThenTo x y z)

instance Semigroup a => Semigroup (Solo a) where
  MkSolo a <> MkSolo b = MkSolo (a <> b)
  stimes n (MkSolo a) = MkSolo (stimes n a)

instance Monoid a => Monoid (Solo a) where
  mempty = MkSolo mempty

instance Functor Solo where
  fmap f (MkSolo a) = MkSolo (f a)

instance Applicative Solo where
  pure x = MkSolo x
  MkSolo f <*> MkSolo x = MkSolo (f x)
  liftA2 f (MkSolo x) (MkSolo y) = MkSolo (f x y)

instance Monad Solo where
  MkSolo x >>= f = f x

instance Foldable Solo where
  foldMap f (MkSolo a) = f a

instance Traversable Solo where
  traverse f (MkSolo a) = fmap MkSolo (f a)
