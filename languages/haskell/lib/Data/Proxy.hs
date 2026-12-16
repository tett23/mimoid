-- Data.Proxy (ADR 0069).
module Data.Proxy (Proxy (..)) where

data Proxy t = Proxy deriving (Eq, Ord, Show, Enum, Bounded)

instance Functor Proxy where
  fmap _ Proxy = Proxy

instance Applicative Proxy where
  pure _ = Proxy
  _ <*> _ = Proxy

instance Monad Proxy where
  _ >>= _ = Proxy
