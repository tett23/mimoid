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
  , void
  , replicateM_
  , (<$)
  , (=<<)
  , sequence
  , sequence_
  ) where

when :: Applicative f => Bool -> f () -> f ()
when b m = if b then m else pure ()

unless :: Applicative f => Bool -> f () -> f ()
unless b m = if b then pure () else m

ap :: Monad m => m (a -> b) -> m a -> m b
ap mf mx = mf >>= \f -> mx >>= \x -> return (f x)

liftM :: Monad m => (a -> b) -> m a -> m b
liftM f m = m >>= \x -> return (f x)

forM :: Monad m => [a] -> (a -> m b) -> m [b]
forM xs f = mapM f xs

forM_ :: Monad m => [a] -> (a -> m b) -> m ()
forM_ xs f = mapM_ f xs

foldM :: Monad m => (b -> a -> m b) -> b -> [a] -> m b
foldM _ z [] = return z
foldM f z (x:xs) = f z x >>= \z' -> foldM f z' xs

void :: Functor f => f a -> f ()
void m = fmap (const ()) m

replicateM_ :: Monad m => Int -> m a -> m ()
replicateM_ n m = if n <= 0 then return () else m >> replicateM_ (n - 1) m
