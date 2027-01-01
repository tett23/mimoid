-- Instances of Control.Monad.Accum, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Accum and Control.Monad.Trans.State.Lazy.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Accum.State.Lazy () where

import Control.Monad.Accum
import Control.Monad.Trans.Class (MonadTrans (lift))
import qualified Control.Monad.Trans.State.Lazy as LazyState

instance (MonadAccum w m) => MonadAccum w (LazyState.StateT s m) where
  look = lift look
  add = lift . add
  accum = lift . accum
