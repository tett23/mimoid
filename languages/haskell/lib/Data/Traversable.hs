-- Data.Traversable (ADR 0069).
module Data.Traversable
  ( Traversable (..)
  , for
  , forM
  , mapM
  , sequence
  , mapAccumL
  , mapAccumR
  , mapAccumM
  , forAccumM
  , fmapDefault
  , foldMapDefault
  ) where

import Data.List (mapAccumL, mapAccumR)
import Prelude

for :: (Traversable t, Applicative f) => t a -> (a -> f b) -> f (t b)
for = flip traverse

forM :: (Traversable t, Monad m) => t a -> (a -> m b) -> m (t b)
forM = flip mapM

newtype StateT s m a = StateT (s -> m (s, a))

runStateT :: StateT s m a -> s -> m (s, a)
runStateT (StateT f) = f

instance Monad m => Functor (StateT s m) where
  fmap f (StateT m) = StateT (\s -> m s >>= \(s', a) -> return (s', f a))

instance Monad m => Applicative (StateT s m) where
  pure a = StateT (\s -> return (s, a))
  StateT mf <*> StateT mx = StateT (\s ->
    mf s >>= \(s', f) -> mx s' >>= \(s'', x) -> return (s'', f x))
  m *> k = m >>= \_ -> k

instance Monad m => Monad (StateT s m) where
  StateT m >>= k = StateT (\s -> m s >>= \(s', a) -> runStateT (k a) s')

mapAccumM :: (Monad m, Traversable t) => (s -> a -> m (s, b)) -> s -> t a -> m (s, t b)
mapAccumM f s t = runStateT (mapM (\x -> StateT (\s' -> f s' x)) t) s

forAccumM :: (Monad m, Traversable t) => s -> t a -> (s -> a -> m (s, b)) -> m (s, t b)
forAccumM s t f = mapAccumM f s t

-- The functors of the two defaults. Those of Data.Functor.* import this module.
newtype Id a = Id a

instance Functor Id where
  fmap f (Id a) = Id (f a)

instance Applicative Id where
  pure = Id
  Id f <*> Id a = Id (f a)
  liftA2 f (Id a) (Id b) = Id (f a b)

fmapDefault :: Traversable t => (a -> b) -> t a -> t b
fmapDefault f t = case traverse (\x -> Id (f x)) t of Id r -> r

newtype Constant m a = Constant m

instance Functor (Constant m) where
  fmap _ (Constant m) = Constant m

instance Monoid m => Applicative (Constant m) where
  pure _ = Constant mempty
  Constant a <*> Constant b = Constant (a <> b)
  liftA2 _ (Constant a) (Constant b) = Constant (a <> b)

foldMapDefault :: (Traversable t, Monoid m) => (a -> m) -> t a -> m
foldMapDefault f t = case traverse (\x -> Constant (f x)) t of Constant m -> m
