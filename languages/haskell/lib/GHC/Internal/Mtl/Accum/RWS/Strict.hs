-- Instances of Control.Monad.Accum, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Accum and Control.Monad.Trans.RWS.Strict.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Accum.RWS.Strict () where

import Control.Monad.Accum
import Control.Monad.Trans.Class (MonadTrans (lift))
import qualified Control.Monad.Trans.RWS.Strict as StrictRWS

instance (MonadAccum w' m, Monoid w) => MonadAccum w' (StrictRWS.RWST r w s m) where
  look = lift look
  add = lift . add
  accum = lift . accum
