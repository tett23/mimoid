-- Data.Functor.Identity (ADR 0069).
module Data.Functor.Identity (Identity (..)) where

newtype Identity a = Identity { runIdentity :: a }
  deriving (Eq, Ord, Show)

instance Functor Identity where
  fmap f (Identity x) = Identity (f x)

instance Applicative Identity where
  {-# INLINE pure #-}
  pure = Identity
  Identity f <*> Identity x = Identity (f x)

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
