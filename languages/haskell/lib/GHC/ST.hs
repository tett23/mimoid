{-# LANGUAGE MagicHash #-}
{-# LANGUAGE RankNTypes #-}
{-# LANGUAGE UnboxedTuples #-}
-- GHC.ST (ADR 0120): State# s -> (# State# s, a #) representation of ST.
module GHC.ST
  ( ST (..)
  , runST
  , unsafeInterleaveST
  ) where

import GHC.Exts (State#, realWorld#)

newtype ST s a = ST (State# s -> (# State# s, a #))

instance Functor (ST s) where
  {-# INLINE fmap #-}
  fmap f (ST g) = ST (\s -> case g s of (# s', a #) -> (# s', f a #))

instance Applicative (ST s) where
  {-# INLINE pure #-}
  pure x = ST (\s -> (# s, x #))
  {-# INLINE (<*>) #-}
  ST f <*> ST x =
    ST (\s -> case f s of (# s1, g #) -> case x s1 of (# s2, a #) -> (# s2, g a #))
  {-# INLINE (*>) #-}
  (*>) = (>>)

instance Monad (ST s) where
  {-# INLINE (>>=) #-}
  ST m >>= k = ST (\s -> case m s of (# s', a #) -> case k a of ST m' -> m' s')
  {-# INLINE (>>) #-}
  ST m >> ST k = ST (\s -> case m s of (# _, _ #) -> k s)

instance Semigroup a => Semigroup (ST s a) where
  a <> b = a >>= \x -> b >>= \y -> return (x <> y)

instance Monoid a => Monoid (ST s a) where
  mempty = return mempty

instance Show (ST s a) where
  showsPrec _ _ = showString "<<ST action>>"

{-# INLINE runST #-}
runST :: (forall s. ST s a) -> a
runST (ST f) = case f realWorld# of (# _, a #) -> a

unsafeInterleaveST :: ST s a -> ST s a
unsafeInterleaveST st = return (runST (prim'unsafeCoerce st))
