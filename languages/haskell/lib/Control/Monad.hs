-- Monad utilities (ADR 0049).
module Control.Monad
  ( Functor (..)
  , Monad (..)
  , MonadFail (..)
  , when
  , unless
  , ap
  , liftM
  , forM
  , forM_
  , mapM
  , mapM_
  , foldM
  , foldM_
  , void
  , replicateM
  , replicateM_
  , filterM
  , guard
  , forever
  , zipWithM
  , zipWithM_
  , MonadPlus (..)
  , msum
  , (<$)
  , (=<<)
  , sequence
  , sequence_
  ) where

import Control.Applicative (Alternative (..), asum)
import Data.Traversable (forM)
import Prelude

class (Alternative m, Monad m) => MonadPlus m where
  mzero :: m a
  mzero = empty
  mplus :: m a -> m a -> m a
  mplus = (<|>)

instance MonadPlus Maybe

instance MonadPlus []

msum :: (Foldable t, MonadPlus m) => t (m a) -> m a
msum = asum

guard :: Alternative f => Bool -> f ()
guard True = pure ()
guard False = empty

when :: Applicative f => Bool -> f () -> f ()
when b m = if b then m else pure ()

unless :: Applicative f => Bool -> f () -> f ()
unless b m = if b then pure () else m

ap :: Monad m => m (a -> b) -> m a -> m b
ap mf mx = mf >>= \f -> mx >>= \x -> return (f x)

liftM :: Monad m => (a -> b) -> m a -> m b
liftM f m = m >>= \x -> return (f x)

forM_ :: (Foldable t, Monad m) => t a -> (a -> m b) -> m ()
forM_ t f = mapM_ f t

foldM :: (Foldable t, Monad m) => (b -> a -> m b) -> b -> t a -> m b
foldM f z0 t = go z0 (toList t)
  where
    go z [] = return z
    go z (x:xs) = f z x >>= \z' -> go z' xs

foldM_ :: (Foldable t, Monad m) => (b -> a -> m b) -> b -> t a -> m ()
foldM_ f z t = foldM f z t >> return ()

void :: Functor f => f a -> f ()
void m = fmap (const ()) m

replicateM :: Applicative m => Int -> m a -> m [a]
replicateM n m = if n <= 0 then pure [] else liftA2 (:) m (replicateM (n - 1) m)

replicateM_ :: Applicative m => Int -> m a -> m ()
replicateM_ n m = if n <= 0 then pure () else m *> replicateM_ (n - 1) m

filterM :: Applicative m => (a -> m Bool) -> [a] -> m [a]
filterM p = foldr (\x -> liftA2 (\keep -> if keep then (x :) else id) (p x)) (pure [])

zipWithM :: Applicative m => (a -> b -> m c) -> [a] -> [b] -> m [c]
zipWithM f xs ys = sequenceA (zipWith f xs ys)

zipWithM_ :: Applicative m => (a -> b -> m c) -> [a] -> [b] -> m ()
zipWithM_ f xs ys = foldr (*>) (pure ()) (zipWith f xs ys)

forever :: Applicative f => f a -> f b
forever a = let a' = a *> a' in a'
