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

import GHC.ST (ST (..), runST, unsafeInterleaveST)

prim'unsafeCoerce :: a -> b

-- An IO action is a function from the state token to the unevaluated result, as in `ST` (ADR 0292).
unsafeIOToST :: IO a -> ST s a
unsafeIOToST m = ST (prim'unsafeCoerce m)

unsafeSTToIO :: ST s a -> IO a
unsafeSTToIO (ST f) = prim'unsafeCoerce f
