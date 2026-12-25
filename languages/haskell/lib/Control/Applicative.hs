-- Control.Applicative (ADR 0069).
module Control.Applicative
  ( Applicative (..)
  , Alternative (..)
  , Const (..)
  , WrappedMonad (..)
  , WrappedArrow (..)
  , ZipList (..)
  , (<$>)
  , (<$)
  , (<**>)
  , asum
  , liftA
  , liftA3
  , optional
  ) where

import Prelude (Applicative (..), Foldable (..), (<$>), (<$), ($), Maybe (..), Functor (..), Traversable (..), Eq, Ord, Show, (++), zipWith, repeat)
import Data.Functor.Const (Const (..))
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
infixl 4 <**>

-- The effects are those of `<*>`, in the order of the arguments.
(<**>) :: Applicative f => f a -> f (a -> b) -> f b
(<**>) = liftA2 (\a f -> f a)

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
liftA3 f a b c = liftA2 f a b <*> c

optional :: Alternative f => f a -> f (Maybe a)
optional v = Just <$> v <|> pure Nothing

asum :: (Foldable t, Alternative f) => t (f a) -> f a
asum = foldr (<|>) empty

-- The instances of the two are not here yet (ADR 0214).
newtype WrappedMonad m a = WrapMonad { unwrapMonad :: m a }

newtype WrappedArrow a b c = WrapArrow { unwrapArrow :: a b c }
