-- Instances of Control.Monad.Select, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Select and Control.Monad.Trans.Maybe.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Select.Maybe () where

import Control.Monad.Select
import Control.Monad.Trans.Class (MonadTrans (lift))
import Control.Monad.Trans.Maybe (MaybeT)

instance (MonadSelect r m) => MonadSelect r (MaybeT m) where
  select = lift . select
