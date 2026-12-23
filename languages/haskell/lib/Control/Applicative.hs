-- Control.Applicative (ADR 0069).
module Control.Applicative
  ( Applicative (pure, (<*>), (*>), (<*), liftA2)
  , Alternative (..)
  , Const (..)
  , ZipList (..)
  , (<$>)
  , (<$)
  , asum
  , liftA
  , liftA2
  , liftA3
  , optional
  ) where

import Prelude (Applicative (..), Foldable (..), liftA2, (<$>), (<$), ($), Maybe (..), Monoid (..), Semigroup (..), Functor (..), Traversable (..), Eq, Ord, Show, (++), zipWith, repeat)
import Data.Proxy (Proxy (..))

class Applicative f => Alternative f where
  empty :: f a
  (<|>) :: f a -> f a -> f a
  some :: f a -> f [a]
  many :: f a -> f [a]
  some v = some_v
    where
      many_v = some_v <|> pure []
      some_v = (:) <$> v <*> many_v
  many v = many_v
    where
      many_v = some_v <|> pure []
      some_v = (:) <$> v <*> many_v

infixl 3 <|>

instance Alternative Maybe where
  empty = Nothing
  Nothing <|> r = r
  l <|> _ = l

instance Alternative [] where
  empty = []
  (<|>) = (++)

instance Alternative Proxy where
  empty = Proxy
  _ <|> _ = Proxy

newtype Const a b = Const { getConst :: a }
  deriving (Eq, Ord, Show)

instance Functor (Const m) where
  fmap _ (Const v) = Const v

instance Monoid m => Applicative (Const m) where
  pure _ = Const mempty
  Const f <*> Const v = Const (mappend f v)

newtype ZipList a = ZipList { getZipList :: [a] }
  deriving (Eq, Ord, Show, Foldable, Traversable)

instance Functor ZipList where
  fmap f (ZipList xs) = ZipList (fmap f xs)

instance Applicative ZipList where
  pure x = ZipList (repeat x)
  ZipList fs <*> ZipList xs = ZipList (zipWith ($) fs xs)

instance Alternative ZipList where
  empty = ZipList []
  ZipList xs0 <|> ZipList ys0 = ZipList (go xs0 ys0)
    where
      go (x : xs) (_ : ys) = x : go xs ys
      go [] ys = ys
      go xs _ = xs

liftA :: Applicative f => (a -> b) -> f a -> f b
liftA f a = pure f <*> a

liftA3 :: Applicative f => (a -> b -> c -> d) -> f a -> f b -> f c -> f d
liftA3 f a b c = fmap f a <*> b <*> c

optional :: Alternative f => f a -> f (Maybe a)
optional v = Just <$> v <|> pure Nothing

asum :: (Foldable t, Alternative f) => t (f a) -> f a
asum = foldr (<|>) empty
