-- Instances of Control.Monad.Accum, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Accum and Control.Monad.Trans.Identity.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Accum.Identity () where

import Control.Monad.Accum
import Control.Monad.Trans.Class (MonadTrans (lift))
import Control.Monad.Trans.Identity (IdentityT)

instance (MonadAccum w m) => MonadAccum w (IdentityT m) where
  look = lift look
  add = lift . add
  accum = lift . accum
