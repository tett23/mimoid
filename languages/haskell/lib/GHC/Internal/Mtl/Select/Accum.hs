-- Instances of Control.Monad.Select, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Select and Control.Monad.Trans.Accum.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Select.Accum () where

import Control.Monad.Select
import Control.Monad.Trans.Accum (AccumT)
import Control.Monad.Trans.Class (MonadTrans (lift))

instance (MonadSelect r m, Monoid w) => MonadSelect r (AccumT w m) where
  select = lift . select
