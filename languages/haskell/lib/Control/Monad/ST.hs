-- The state thread monad (ADR 0049); see Control.Monad.ST.Unsafe.
module Control.Monad.ST (ST, runST, stToIO, RealWorld) where

import GHC.Exts (RealWorld)
import GHC.ST (ST (..), runST)
import Prelude (IO (..))

{-# INLINE stToIO #-}
stToIO :: ST RealWorld a -> IO a
stToIO (ST m) = IO m
