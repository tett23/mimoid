{-# LANGUAGE MagicHash #-}
{-# LANGUAGE RankNTypes #-}
{-# LANGUAGE UnboxedTuples #-}
-- The state thread monad and its conversions from and to IO (ADR 0049, ADR 0069, ADR 0120).
module Control.Monad.ST.Unsafe
  ( ST (..)
  , runST
  , unsafeIOToST
  , unsafeSTToIO
  , unsafeInterleaveST
  ) where

import GHC.ST (ST (..), runST)

prim'runIO :: IO a -> a
prim'seq :: a -> b -> b

unsafeIOToST :: IO a -> ST s a
unsafeIOToST m = ST (\s -> let a = prim'runIO m in prim'seq a (# s, a #))

unsafeSTToIO :: ST s a -> IO a
unsafeSTToIO st = return () >>= \_ -> return (runST st)

unsafeInterleaveST :: ST s a -> ST s a
unsafeInterleaveST st = return (runST st)
