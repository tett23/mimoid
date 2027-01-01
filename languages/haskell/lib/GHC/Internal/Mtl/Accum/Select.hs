-- Instances of Control.Monad.Accum, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Accum and Control.Monad.Trans.Select.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Accum.Select () where

import Control.Monad.Accum
import Control.Monad.Trans.Class (MonadTrans (lift))
import Control.Monad.Trans.Select (SelectT)

instance (MonadAccum w m) => MonadAccum w (SelectT r m) where
  look = lift look
  add = lift . add
  accum = lift . accum
