-- Instances of Control.Monad.Select, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Select and Control.Monad.Trans.State.Lazy.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Select.State.Lazy () where

import Control.Monad.Select
import Control.Monad.Trans.Class (MonadTrans (lift))
import qualified Control.Monad.Trans.State.Lazy as LazyState

instance (MonadSelect w m) => MonadSelect w (LazyState.StateT s m) where
  select = lift . select
