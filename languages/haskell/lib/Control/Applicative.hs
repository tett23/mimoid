{-# LANGUAGE TypeFamilies #-}
-- Control.Applicative (ADR 0069, ADR 0214).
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

import Data.Functor.Const (Const (..))
import GHC.Internal.Base (Alternative (..), MonadPlus (..))
import GHC.Internal.Control.Arrow (Arrow (..), ArrowPlus (..), ArrowZero (..), (>>>))
import qualified GHC.IsList as L
import Prelude (Applicative (..), Eq, Foldable (..), Functor (..), Maybe (..), Monad (..), Ord, Show, Traversable (..), const, repeat, uncurry, zipWith, ($), (.), (<$), (<$>))

infixl 4 <**>

-- The effects are those of `<*>`, in the order of the arguments.
(<**>) :: Applicative f => f a -> f (a -> b) -> f b
(<**>) = liftA2 (\a f -> f a)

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

-- In GHC this instance is in GHC.IsList. A program that names the type imports this module.
instance L.IsList (ZipList a) where
  type Item (ZipList a) = a
  fromList = ZipList
  toList = getZipList

liftA :: Applicative f => (a -> b) -> f a -> f b
liftA f a = pure f <*> a

liftA3 :: Applicative f => (a -> b -> c -> d) -> f a -> f b -> f c -> f d
liftA3 f a b c = liftA2 f a b <*> c

optional :: Alternative f => f a -> f (Maybe a)
optional v = Just <$> v <|> pure Nothing

asum :: (Foldable t, Alternative f) => t (f a) -> f a
asum = foldr (<|>) empty

newtype WrappedMonad m a = WrapMonad { unwrapMonad :: m a }

instance Monad m => Functor (WrappedMonad m) where
  fmap f (WrapMonad v) = WrapMonad (v >>= \x -> return (f x))

instance Monad m => Applicative (WrappedMonad m) where
  pure x = WrapMonad (pure x)
  WrapMonad f <*> WrapMonad v = WrapMonad (f >>= \g -> v >>= \x -> return (g x))
  liftA2 f (WrapMonad u) (WrapMonad v) = WrapMonad (u >>= \x -> v >>= \y -> return (f x y))

instance Monad m => Monad (WrappedMonad m) where
  WrapMonad v >>= f = WrapMonad (v >>= \x -> unwrapMonad (f x))
  WrapMonad u >> WrapMonad v = WrapMonad (u >> v)

instance MonadPlus m => Alternative (WrappedMonad m) where
  empty = WrapMonad mzero
  WrapMonad u <|> WrapMonad v = WrapMonad (u `mplus` v)

newtype WrappedArrow a b c = WrapArrow { unwrapArrow :: a b c }

instance Arrow a => Functor (WrappedArrow a b) where
  fmap f (WrapArrow a) = WrapArrow (a >>> arr f)

instance Arrow a => Applicative (WrappedArrow a b) where
  pure x = WrapArrow (arr (const x))
  liftA2 f (WrapArrow u) (WrapArrow v) = WrapArrow (u &&& v >>> arr (uncurry f))

instance (ArrowZero a, ArrowPlus a) => Alternative (WrappedArrow a b) where
  empty = WrapArrow zeroArrow
  WrapArrow u <|> WrapArrow v = WrapArrow (u <+> v)
