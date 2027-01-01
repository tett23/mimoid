-- Instances of Control.Monad.Select, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Select and Control.Monad.Trans.RWS.Lazy.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Select.RWS.Lazy () where

import Control.Monad.Select
import Control.Monad.Trans.Class (MonadTrans (lift))
import qualified Control.Monad.Trans.RWS.Lazy as LazyRWS

instance (MonadSelect w' m, Monoid w) => MonadSelect w' (LazyRWS.RWST r w s m) where
  select = lift . select
