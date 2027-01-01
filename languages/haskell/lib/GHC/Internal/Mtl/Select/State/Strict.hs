-- Instances of Control.Monad.Select, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Select and Control.Monad.Trans.State.Strict.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Select.State.Strict () where

import Control.Monad.Select
import Control.Monad.Trans.Class (MonadTrans (lift))
import qualified Control.Monad.Trans.State.Strict as StrictState

instance (MonadSelect w m) => MonadSelect w (StrictState.StateT s m) where
  select = lift . select
