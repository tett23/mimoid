{-# LANGUAGE MagicHash #-}
{-# LANGUAGE RankNTypes #-}
{-# LANGUAGE UnboxedTuples #-}
-- GHC.ST (ADR 0120): State# s -> (# State# s, a #) representation of ST.
module GHC.ST
  ( ST (..)
  , runST
  ) where

import GHC.Exts (State#, realWorld#)

newtype ST s a = ST (State# s -> (# State# s, a #))

instance Functor (ST s) where
  fmap f (ST g) = ST (\s -> case g s of (# s', a #) -> (# s', f a #))

instance Applicative (ST s) where
  pure x = ST (\s -> (# s, x #))
  ST f <*> ST x =
    ST (\s -> case f s of (# s1, g #) -> case x s1 of (# s2, a #) -> (# s2, g a #))

instance Monad (ST s) where
  ST m >>= k = ST (\s -> case m s of (# s', a #) -> case k a of ST m' -> m' s')

runST :: (forall s. ST s a) -> a
runST (ST f) = case f realWorld# of (# _, a #) -> a
