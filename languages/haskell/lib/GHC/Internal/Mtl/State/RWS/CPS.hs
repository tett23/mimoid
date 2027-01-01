-- Instances of Control.Monad.State.Class, from mtl 2.3.1. The compiler loads this module with both
-- Control.Monad.State.Class and Control.Monad.Trans.RWS.CPS.
{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, UndecidableInstances #-}
module GHC.Internal.Mtl.State.RWS.CPS () where

import Control.Monad.State.Class
import qualified Control.Monad.Trans.RWS.CPS as CPSRWS

instance (Monad m, Monoid w) => MonadState s (CPSRWS.RWST r w s m) where
    get = CPSRWS.get
    put = CPSRWS.put
    state = CPSRWS.state
