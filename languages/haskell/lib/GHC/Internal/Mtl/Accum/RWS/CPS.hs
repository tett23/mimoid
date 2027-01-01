-- Instances of Control.Monad.Accum, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.Accum and Control.Monad.Trans.RWS.CPS.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.Accum.RWS.CPS () where

import Control.Monad.Accum
import Control.Monad.Trans.Class (MonadTrans (lift))
import qualified Control.Monad.Trans.RWS.CPS as CPSRWS

instance (MonadAccum w' m) => MonadAccum w' (CPSRWS.RWST r w s m) where
  look = lift look
  add = lift . add
  accum = lift . accum
