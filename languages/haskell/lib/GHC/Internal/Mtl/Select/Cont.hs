-- Instances of Control.Monad.Select, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Select and Control.Monad.Trans.Cont.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Select.Cont () where

import Control.Monad.Select
import Control.Monad.Trans.Class (MonadTrans (lift))
import Control.Monad.Trans.Cont (ContT)

instance (MonadSelect r' m) => MonadSelect r' (ContT r m) where
  select = lift . select
